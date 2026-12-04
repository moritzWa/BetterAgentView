
#[test]
#[ignore="small matched real-data generation/cancellation sequence"]
fn focused041_typing() {
    assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");
    let label=std::env::var("FOCUS041_LABEL").unwrap();
    let indices=vec![
      HistoryIndex::for_files(crate::file_history::FileProvider::Claude,"/Users/m/.claude".into()).unwrap(),
      HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap(),
      HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap()];
    let mut eligible:HashSet<String>=crate::hidden::HiddenSessions::load_default().unwrap().list().into_iter().map(|r|r.id).collect();
    for i in &indices {for r in i.file_sessions().unwrap(){eligible.insert(r.id);}}
    assert_eq!(eligible.len(),15315);
    fn cpu()->(f64,f64){unsafe{let mut r:libc::rusage=std::mem::zeroed();assert_eq!(libc::getrusage(libc::RUSAGE_SELF,&mut r),0);(r.ru_utime.tv_sec as f64+r.ru_utime.tv_usec as f64/1e6,r.ru_stime.tv_sec as f64+r.ru_stime.tv_usec as f64/1e6)}}
    fn sig(m:&Matches)->String{use sha2::{Digest,Sha256};let v:Vec<_>=m.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();format!("{:x}",Sha256::digest(serde_json::to_vec(&v).unwrap()))}
    let words=["lea","lead","arch","archi","archiv","archiv ","archiv l","archiv li","archiv lic","archiv li","archiv l","archiv","err","erro","error","the","lead","archiv lic"];
    let mut records=Vec::new();let mut finals=Vec::new();
    for trial in 0..3 {for spacing in [60u64,90,120,0] {
      let mut search=PickerSearch::start(); search.set_inventory((1,false),||eligible.clone());
      let mut inputs:Vec<serde_json::Value>=Vec::new(); let mut receipts=Vec::new();let mut times=std::collections::BTreeMap::new();
      let before=cpu();let start=Instant::now();let mut final_map=None;
      for (pos,needle) in words.iter().enumerate() {
       let target=start+Duration::from_millis(pos as u64*spacing);
       while Instant::now()<target {
        while let Ok(done)=search.results.try_recv(){
         let accepted=search.accepts(&done);let eligible_n=done.matches.keys().filter(|id|eligible.contains(*id)).count();
         let latency=times.get(&done.generation).map(|t:&Instant|t.elapsed().as_secs_f64()*1000.0);
         receipts.push(serde_json::json!({"at_ms":start.elapsed().as_secs_f64()*1000.0,"generation":done.generation,"needle":done.needle,"accepted":accepted,"requested":search.requested(),"latest_generation":search.generation(),"complete":done.complete,"matches":done.matches.len(),"eligible":eligible_n,"latency_ms":latency}));
        }
        std::thread::sleep(Duration::from_micros(200));
       }
       let request_at=Instant::now();search.request(needle,&indices);let generation=search.generation();times.insert(generation,request_at);
       inputs.push(serde_json::json!({"pos":pos,"needle":needle,"generation":generation,"at_ms":request_at.duration_since(start).as_secs_f64()*1000.0,"request_call_ms":request_at.elapsed().as_secs_f64()*1000.0}));
      }
      let last_generation=search.generation();let last_time=*times.get(&last_generation).unwrap();let deadline=Instant::now()+Duration::from_secs(15);
      let mut final_latency=None;
      while final_map.is_none(){
       assert!(Instant::now()<deadline,"typing final deadline");
       while let Ok(done)=search.results.try_recv(){
        let accepted=search.accepts(&done);let eligible_n=done.matches.keys().filter(|id|eligible.contains(*id)).count();
        let latency=times.get(&done.generation).map(|t|t.elapsed().as_secs_f64()*1000.0);
        receipts.push(serde_json::json!({"at_ms":start.elapsed().as_secs_f64()*1000.0,"generation":done.generation,"needle":done.needle,"accepted":accepted,"requested":search.requested(),"latest_generation":search.generation(),"complete":done.complete,"matches":done.matches.len(),"eligible":eligible_n,"latency_ms":latency}));
        if accepted && done.complete && done.generation==last_generation {final_latency=Some(last_time.elapsed().as_secs_f64()*1000.0);final_map=Some(done.matches);}
       }
       if final_map.is_none(){std::thread::sleep(Duration::from_micros(200));}
      }
      let wall=start.elapsed().as_secs_f64()*1000.0;let after=cpu();
      let found=final_map.unwrap();let final_sig=sig(&found);
      let firsts:Vec<_>=inputs.iter().map(|input|{
       let first=receipts.iter().find(|r|r["generation"]==input["generation"]&&r["accepted"]==true&&r["eligible"].as_u64().unwrap()>0);
       serde_json::json!({"input":input,"first_meaningful_ms":first.map(|r|r["latency_ms"].clone()),"complete_before_superseded":receipts.iter().any(|r|r["generation"]==input["generation"]&&r["accepted"]==true&&r["complete"]==true)})
      }).collect();
      records.push(serde_json::json!({"trial":trial,"spacing_ms":spacing,"wall_ms":wall,"cpu_user_ms":(after.0-before.0)*1000.0,"cpu_system_ms":(after.1-before.1)*1000.0,"inputs":firsts,"receipts":receipts,"final_after_last_key_ms":final_latency,"final_signature":final_sig}));
      finals.push(found);
      drop(search);
    }}
    let mut expected=Matches::new();let flag=Arc::new(AtomicBool::new(false));
    for i in &indices {let s=i.open_searcher(flag.clone()).unwrap();let mut found=Matches::new();i.fetch_rows(&s,"archiv lic",3000,&||false,&mut|r|{i.rank_row(&mut found,r,"archiv lic");false}).unwrap().unwrap();merge(&mut expected,found);}
    let truth=sig(&expected);let valid=finals.iter().all(|f|sig(f)==truth);
    let out=serde_json::json!({"label":label,"worker_only":true,"inventory":eligible.len(),"records":records,"all_final_snippet_signatures_match_own_deep_truth":valid,"deep_truth_signature":truth,"note":"Raw Done channel drained, not poll-filtered. accepted uses actual generation/needle guard. Each sequence has fresh worker/no prime. Zero-spacing burst deliberately coalesces; report separately. Process getrusage excludes teardown and truth/signatures; not model or GUI CPU. No internal SQL-start instrumentation, so no-queue claim is bounded to observed final-current completion, not proof every superseded queued message was never visited."});
    std::fs::write(format!("/home/cua/bench/results/{label}-typing.json"),serde_json::to_vec_pretty(&out).unwrap()).unwrap();assert!(valid,"typing final differs from direct deep truth");
}
