// BENCH ONLY: support for cfgtest timers inside the actual041 fetch_rows_resuming method.
#[derive(Default)]
pub(super) struct Resume041Profile { pub(super) generation:Duration,pub(super) snapshot_begin:Duration,pub(super) snapshot_token:Duration,pub(super) prepare:Duration,pub(super) query:Duration,pub(super) step:Duration,pub(super) get_meta:Duration,pub(super) get_text:Duration,pub(super) lowercase:Duration,pub(super) visit:Duration }
pub(super) fn resume041_cache(s:&Searcher)->(i32,i32){unsafe{let mut h=0;let mut m=0;let mut hi=0;assert_eq!(rusqlite::ffi::sqlite3_db_status(s.db.handle(),rusqlite::ffi::SQLITE_DBSTATUS_CACHE_HIT,&mut h,&mut hi,0),0);assert_eq!(rusqlite::ffi::sqlite3_db_status(s.db.handle(),rusqlite::ffi::SQLITE_DBSTATUS_CACHE_MISS,&mut m,&mut hi,0),0);(h,m)}}

static RESUME041_ON:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
static RESUME041_EPOCH:std::sync::OnceLock<Instant>=std::sync::OnceLock::new();
static RESUME041_EVENTS:std::sync::Mutex<Vec<serde_json::Value>>=std::sync::Mutex::new(Vec::new());
pub(crate) fn resume041_enabled()->bool{RESUME041_ON.load(Ordering::Relaxed)}
pub(crate) fn resume041_set(on:bool){RESUME041_EPOCH.get_or_init(Instant::now);RESUME041_EVENTS.lock().unwrap().clear();RESUME041_ON.store(on,Ordering::Relaxed);}
pub(crate) fn resume041_event(kind:&str,detail:serde_json::Value){if !resume041_enabled(){return;}let at=RESUME041_EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()*1000.0;RESUME041_EVENTS.lock().unwrap().push(serde_json::json!({"at_ms":at,"event":kind,"thread":std::thread::current().name(),"detail":detail}));}
pub(crate) fn resume041_events()->Vec<serde_json::Value>{RESUME041_EVENTS.lock().unwrap().clone()}
pub(super) fn resume041_profile(p:&Resume041Profile)->serde_json::Value{let m=|d:Duration|d.as_secs_f64()*1000.0;serde_json::json!({"generation_ms":m(p.generation),"snapshot_begin_ms":m(p.snapshot_begin),"snapshot_token_ms":m(p.snapshot_token),"prepare_ms":m(p.prepare),"bind_query_ms":m(p.query),"step_ms":m(p.step),"meta_get_ms":m(p.get_meta),"text_copy_ms":m(p.get_text),"ascii_lower_ms":m(p.lowercase),"visit_rank_ms":m(p.visit)})}

fn resume041_signature(rows:&[CachedRow],hits:&BTreeMap<String,SearchHit>)->serde_json::Value{
 use sha2::{Digest,Sha256};let hash=|v:&serde_json::Value|format!("{:x}",Sha256::digest(serde_json::to_vec(v).unwrap()));
 let rs:Vec<_>=rows.iter().map(|r|(r.id,&r.root,&r.text,r.created_ms)).collect();let hs:Vec<_>=hits.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();
 serde_json::json!({"ordered_rows_sha256":hash(&serde_json::to_value(rs).unwrap()),"hits_sha256":hash(&serde_json::to_value(hs).unwrap()),"rows":rows.len(),"hits":hits.len()})
}
fn resume041_queries(needle:&str,prefix:Option<&Continuation>)->Vec<(String,Vec<rusqlite::types::Value>)>{
 let mut queries=candidate_queries(true,needle,&needle.trim().to_ascii_lowercase(),3000);
 for (position,(sql,values)) in queries.iter_mut().enumerate(){if let Some(p)=prefix{let c=&p.queries[position];*values.last_mut().unwrap()=rusqlite::types::Value::Integer(3000-c.count);if let Some(last)=c.last_id{let at=sql.find("ORDER BY").unwrap();sql.insert_str(at,&format!("AND f.rowid < ?{} ",values.len()+1));values.push(rusqlite::types::Value::Integer(last));}}}queries.into_iter().enumerate().filter(|(at,_)|prefix.map_or(true,|p|!p.queries[*at].exhausted&&p.queries[*at].count<3000)).map(|(_,q)|q).collect()
}
fn resume041_plans(s:&Searcher,queries:&[(String,Vec<rusqlite::types::Value>)])->Vec<serde_json::Value>{queries.iter().map(|(sql,values)|{
 let mut st=s.db.prepare(&("EXPLAIN QUERY PLAN ".to_string()+sql)).unwrap();let rows:Vec<_>=st.query_map(rusqlite::params_from_iter(values),|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?))).unwrap().map(|r|r.unwrap()).collect();serde_json::json!({"sql":sql,"values":format!("{:?}",values),"plan":rows})}).collect()}
fn resume041_forced_scan(index:&HistoryIndex,s:&Searcher,needle:&str,queries:&[(String,Vec<rusqlite::types::Value>)],prefix:&[CachedRow],cross:bool)->(f64,serde_json::Value){
 let mut rows=prefix.to_vec();let mut hits=BTreeMap::new();let mut seen:std::collections::HashSet<_>=rows.iter().map(|r|r.id).collect();let start=Instant::now();let snapshot=s.db.unchecked_transaction().unwrap();
 for r in &rows{index.rank_row(&mut hits,r,needle);}
 for (sql,values) in queries {let sql=if cross{sql.replace("messages_fts f JOIN documents d","messages_fts f CROSS JOIN documents d")}else{sql.clone()};let mut st=snapshot.prepare_cached(&sql).unwrap();let mut found=st.query(rusqlite::params_from_iter(values)).unwrap();while let Some(r)=found.next().unwrap(){let id=r.get(0).unwrap();if !seen.insert(id){continue;}let text:String=r.get(2).unwrap();let row=CachedRow{id,root:r.get(1).unwrap(),lower:text.to_ascii_lowercase(),text,created_ms:r.get(3).unwrap()};index.rank_row(&mut hits,&row,needle);rows.push(row);}}
 drop(snapshot);let elapsed=start.elapsed().as_secs_f64()*1000.0;(elapsed,resume041_signature(&rows,&hits))
}
#[test]
#[ignore="small full vs resumed exact041 SQL plan/path diagnosis"]
fn resume041_direct(){
 assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");lower_worker_priority();
 let indices=vec![("claude",HistoryIndex::for_files(crate::file_history::FileProvider::Claude,"/Users/m/.claude".into()).unwrap()),("codex",HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap()),("opencode",HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap())];
 let mut eligible:std::collections::HashSet<String>=crate::hidden::HiddenSessions::load_default().unwrap().list().into_iter().map(|r|r.id).collect();for (_,i) in &indices{for r in i.file_sessions().unwrap(){eligible.insert(r.id);}}assert_eq!(eligible.len(),15315);
 let mut groups=Vec::new();
 for needle in ["lead","archiv lic"]{for mode in ["solo","concurrent"]{for style in ["full","resumed"]{
  resume041_set(true);let barrier=std::sync::Barrier::new(if mode=="concurrent"{3}else{1});
  let run=|provider:&str,index:&HistoryIndex|{
   lower_worker_priority();let searcher=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();let mmap:i64=searcher.db.query_row("PRAGMA mmap_size",[],|r|r.get(0)).unwrap();let cache:i64=searcher.db.query_row("PRAGMA cache_size",[],|r|r.get(0)).unwrap();let mut records=Vec::new();let mut captured_prefix=None;
   for pass in 0..3{
    barrier.wait();let before=resume041_cache(&searcher);let start=Instant::now();let mut fast_ms=0.0;let mut fast_rows=0;let mut prefix=None;
    if style=="resumed"{let t=Instant::now();let mut n=0;let mut fast_hits=BTreeMap::new();let f=index.fetch_rows(&searcher,needle,300,&||false,&mut|r|{n+=1;index.rank_row(&mut fast_hits,r,needle);n>=75&&fast_hits.keys().any(|id|eligible.contains(id))}).unwrap().unwrap();fast_ms=t.elapsed().as_secs_f64()*1000.0;fast_rows=f.rows.len();if pass==0{captured_prefix=f.continuation.as_ref().map(|c|(f.rows.clone(),c.clone()));}prefix=f.continuation.map(|c|(f.rows,c));}
    let mut hits=BTreeMap::new();let deep_start=Instant::now();let f=index.fetch_rows_resuming(&searcher,needle,3000,&||false,&mut|r|{index.rank_row(&mut hits,r,needle);false},prefix).unwrap().unwrap();let deep_ms=deep_start.elapsed().as_secs_f64()*1000.0;let total_ms=start.elapsed().as_secs_f64()*1000.0;let after=resume041_cache(&searcher);barrier.wait();
    records.push(serde_json::json!({"pass":pass,"cache":if pass==0{"fresh_connection_first_call"}else{"repeat_same_connection"},"provider":provider,"mmap_actual":mmap,"cache_size":cache,"fast_ms":fast_ms,"fast_rows":fast_rows,"deep_ms":deep_ms,"total_ms":total_ms,"cache_hits":after.0-before.0,"cache_misses":after.1-before.1,"signature":resume041_signature(&f.rows,&hits)}));
   }
   barrier.wait();let full_queries=resume041_queries(needle,None);let plans_full=resume041_plans(&searcher,&full_queries);let mut plans_resumed=Vec::new();let mut cross=serde_json::Value::Null;
   if let Some((rows,continuation))=captured_prefix{
    let qs=resume041_queries(needle,Some(&continuation));plans_resumed=resume041_plans(&searcher,&qs);
    let reversed=plans_resumed.iter().any(|p|p["plan"].as_array().unwrap().first().map_or(false,|r|r[3].as_str().unwrap().contains("SEARCH d ")));
    if reversed{let cqs:Vec<_>=qs.iter().map(|(q,v)|(q.replace("messages_fts f JOIN documents d","messages_fts f CROSS JOIN documents d"),v.clone())).collect();let cplans=resume041_plans(&searcher,&cqs);let mut probes=Vec::new();for repeat in 0..3{for cross_ in [false,true]{let (ms,sig)=resume041_forced_scan(index,&searcher,needle,&qs,&rows,cross_);probes.push(serde_json::json!({"repeat":repeat,"cross_join":cross_,"total_ms":ms,"signature":sig,"matches_actual":sig==records[0]["signature"]}));}}cross=serde_json::json!({"trigger":"Recorded resumed plan begins SEARCH d rather than FTS; only then CROSS JOIN probe permitted","plans":cplans,"records":probes});}
   }
   barrier.wait();serde_json::json!({"provider":provider,"records":records,"full_plans":plans_full,"resumed_plans":plans_resumed,"conditional_cross_join":cross})
  };
  let provider_groups=if mode=="solo"{indices.iter().map(|(p,i)|run(p,i)).collect::<Vec<_>>()}else{std::thread::scope(|scope|{let hs:Vec<_>=indices.iter().map(|(p,i)|{let run=&run;scope.spawn(move||run(p,i))}).collect();hs.into_iter().map(|h|h.join().unwrap()).collect::<Vec<_>>()})};
  let events=resume041_events();resume041_set(false);groups.push(serde_json::json!({"query":needle,"mode":mode,"style":style,"providers":provider_groups,"events":events}));
 }}}
 let mut signatures=std::collections::BTreeMap::new();for g in &groups{for p in g["providers"].as_array().unwrap(){for r in p["records"].as_array().unwrap(){let key=format!("{}|{}",g["query"],p["provider"]);if let Some(old)=signatures.insert(key,r["signature"].clone()){assert_eq!(old,r["signature"],"full/resume/native orderedrows+metadata/snippet mismatch");}}}}
 std::fs::write("/home/cua/bench/results/resume041-direct.json",serde_json::to_vec_pretty(&serde_json::json!({"candidate":"041df39","groups":groups,"all_native_full_resume_ordered_rows_and_hit_snippet_signatures_equal":true,"note":"Small2query diagnosis only. Everygroup freshreader,firstcall separated from2repeats; resumed fast75/300 anddeep3000 reuse samepersistentreader. Solo/concurrent3. Plans/signatures aftertiming andbarrier. Actualmethod withcfgtestphasetimers, no separate timedreplica. CROSSJOIN evaluated only if recordedresumedfirstplanSEARCH d."})).unwrap()).unwrap();
}
