
#[test]
#[ignore="one new lead query timeline plus small traceoff controls"]
fn resume041_worker_timeline(){
 assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");
 let indices=vec![HistoryIndex::for_files(crate::file_history::FileProvider::Claude,"/Users/m/.claude".into()).unwrap(),HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap(),HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap()];
 let mut eligible:HashSet<String>=crate::hidden::HiddenSessions::load_default().unwrap().list().into_iter().map(|r|r.id).collect();for i in &indices{for r in i.file_sessions().unwrap(){eligible.insert(r.id);}}assert_eq!(eligible.len(),15315);
 let query=std::env::var("RESUME041_QUERY").unwrap_or("lead".into());let mut records=Vec::new();
 let truth:serde_json::Value=serde_json::from_slice(&std::fs::read("/home/cua/bench/results/focus041-old.json").unwrap()).unwrap();let expected=truth["records"].as_array().unwrap().iter().find(|r|r["query"]==query).unwrap()["final_signature"].as_str().unwrap();
 for (trial,trace) in [false,true,true,false].into_iter().enumerate(){
  crate::history_index::tests::resume041_set(trace);
  resume041_trace!("test.start",serde_json::json!({"trial":trial,"needle":query}));
  let mut search=PickerSearch::start();search.set_inventory((1,false),||eligible.clone());let started=Instant::now();search.request(&query,&indices);let generation=search.generation();let deadline=started+Duration::from_secs(15);let mut first=None;let mut receipts=Vec::new();
  let found=loop {assert!(Instant::now()<deadline);let mut final_map=None;while let Ok(done)=search.results.try_recv(){
    let now=Instant::now();let accepted=search.accepts(&done);let count=done.matches.keys().filter(|id|eligible.contains(*id)).count();if accepted&&count>0&&first.is_none(){first=Some(now.duration_since(started).as_secs_f64()*1000.0);}
    resume041_trace!("collector.receive",serde_json::json!({"generation":done.generation,"needle":done.needle,"complete":done.complete,"accepted":accepted,"eligible":count}));
    receipts.push(serde_json::json!({"elapsed_ms":now.duration_since(started).as_secs_f64()*1000.0,"generation":done.generation,"complete":done.complete,"eligible":count,"accepted":accepted}));
    if accepted&&done.complete{final_map=Some(done.matches);}
  }if let Some(m)=final_map{break m;}std::thread::sleep(Duration::from_micros(200));};
  let complete_ms=started.elapsed().as_secs_f64()*1000.0;search.cancel();drop(search);
  use sha2::{Digest,Sha256};let tuples:Vec<_>=found.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();let signature=format!("{:x}",Sha256::digest(serde_json::to_vec(&tuples).unwrap()));
  let events=crate::history_index::tests::resume041_events();crate::history_index::tests::resume041_set(false);
  records.push(serde_json::json!({"trial":trial,"trace":trace,"query":query,"generation":generation,"first_ms":first,"complete_ms":complete_ms,"receipts":receipts,"events":events,"signature":signature,"matches_original79":signature==expected}));
 }
 assert!(records.iter().all(|r|r["matches_original79"]==true));
 std::fs::write(format!("/home/cua/bench/results/resume041-worker-{}.json",query.replace(' ',"_")),serde_json::to_vec_pretty(&serde_json::json!({"candidate":"041df39","records":records,"worker_only":true,"note":"Four fresh worker instances, ONE previously unrequested whole query per instance, no warm-on-open prime. OFF/ON/ON/OFF tiny observer control. No UI apply or frames. Origin is shared monotonic Instant across request/worker/provider/collector; phases from actual cfgtest-instrumented041 function."})).unwrap()).unwrap();
}
