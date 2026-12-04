// BENCH ONLY: inside history_index::tests; standalone direct fetch, no worker/app.
#[derive(Default)]
struct Bench79Fetch {
    cache_hits: i32, cache_misses: i32,
    total: Duration, generation: Duration, prepare: Duration, query: Duration,
    step: Duration, get_meta: Duration, get_text: Duration, lowercase: Duration, visit: Duration,
    rows: Vec<CachedRow>, hits: BTreeMap<String, SearchHit>, complete: bool,
}
fn bench79_cache(searcher:&Searcher) -> (i32,i32) {
    unsafe {
        let mut hits=0;let mut misses=0;let mut high=0;
        assert_eq!(rusqlite::ffi::sqlite3_db_status(searcher.db.handle(),rusqlite::ffi::SQLITE_DBSTATUS_CACHE_HIT,&mut hits,&mut high,0),0);
        assert_eq!(rusqlite::ffi::sqlite3_db_status(searcher.db.handle(),rusqlite::ffi::SQLITE_DBSTATUS_CACHE_MISS,&mut misses,&mut high,0),0);
        (hits,misses)
    }
}
fn bench79_core(index: &HistoryIndex, searcher: &Searcher, needle: &str, fast: bool,
    instrumented: bool, eligible: &std::collections::HashSet<String>, eligible_fast: bool) -> Bench79Fetch {
    let before=bench79_cache(searcher);
    let started=Instant::now();let mut p=Bench79Fetch::default();
    let lowered=needle.trim().to_ascii_lowercase();let limit=if fast {300}else{3000};
    let stop=|best: &BTreeMap<String,SearchHit>, seen: usize| {
        fast && seen>=75 && if eligible_fast {best.keys().any(|id|eligible.contains(id))}else{!best.is_empty()}
    };
    if !instrumented {
        let mut seen=0;
        let f=index.fetch_rows(searcher,needle,limit,&||false,&mut |row|{
            seen+=1;index.rank_row(&mut p.hits,row,&lowered);stop(&p.hits,seen)
        }).unwrap().unwrap();
        p.rows=f.rows;p.complete=f.complete;p.total=started.elapsed();let after=bench79_cache(searcher);p.cache_hits=after.0-before.0;p.cache_misses=after.1-before.1;return p;
    }
    macro_rules! timed {($bucket:ident,$expr:expr)=>{{let t=Instant::now();let out=$expr;p.$bucket+=t.elapsed();out}};}
    let queries=timed!(generation,candidate_queries(searcher.v2,needle,&lowered,limit));
    let mut seen=std::collections::HashSet::new();let mut complete=true;
    'queries: for (sql,values) in queries {
        let mut statement=timed!(prepare,searcher.db.prepare_cached(&sql)).unwrap();
        let mut found=timed!(query,statement.query(rusqlite::params_from_iter(values))).unwrap();
        let mut count=0i64;
        loop {
            let row=timed!(step,found.next()).unwrap();let Some(row)=row else{break};count+=1;
            let id:i64=timed!(get_meta,row.get(0)).unwrap();if !seen.insert(id){continue;}
            let text:String=timed!(get_text,row.get(2)).unwrap();
            let root:String=timed!(get_meta,row.get(1)).unwrap();
            let lower=timed!(lowercase,text.to_ascii_lowercase());
            let created_ms:i64=timed!(get_meta,row.get(3)).unwrap();
            let cached=CachedRow{id,root,lower,text,created_ms};
            let stop_now=timed!(visit,{
                index.rank_row(&mut p.hits,&cached,&lowered);stop(&p.hits,p.rows.len()+1)
            });
            p.rows.push(cached);
            if stop_now {complete=false;break 'queries;}
        }
        if count>=limit {complete=false;}
    }
    p.complete=complete;p.total=started.elapsed();let after=bench79_cache(searcher);p.cache_hits=after.0-before.0;p.cache_misses=after.1-before.1;p
}
fn bench79_json(p:Bench79Fetch,provider:&str,pass:usize,open_ms:f64,start_ms:f64,end_ms:f64) -> serde_json::Value {
    use sha2::{Digest,Sha256};
    let ids:Vec<_>=p.rows.iter().map(|r|r.id).collect();
    let hits:Vec<_>=p.hits.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms)).collect();
    let ms=|d:Duration|d.as_secs_f64()*1000.0;
    let accounted=p.generation+p.prepare+p.query+p.step+p.get_meta+p.get_text+p.lowercase+p.visit;
    serde_json::json!({"provider":provider,"sqlite_cache_hits":p.cache_hits,"sqlite_cache_misses":p.cache_misses,"pass":pass,"cache":if pass==0{"first_connection_query"}else{"warm_same_connection"},"connection_open_ms":open_ms,"start_offset_ms":start_ms,"end_offset_ms":end_ms,"total_ms":ms(p.total),"candidate_generation_ms":ms(p.generation),"prepare_ms":ms(p.prepare),"bind_query_ms":ms(p.query),"sqlite_step_ms":ms(p.step),"row_meta_get_ms":ms(p.get_meta),"text_string_get_copy_ms":ms(p.get_text),"ascii_lowercase_ms":ms(p.lowercase),"visit_rank_and_stop_ms":ms(p.visit),"other_and_timer_ms":ms(p.total.saturating_sub(accounted)),"rows":p.rows.len(),"hits":p.hits.len(),"complete":p.complete,"text_bytes":p.rows.iter().map(|r|r.text.len()).sum::<usize>(),"ids_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(&ids).unwrap())),"hits_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(&hits).unwrap()))})
}
#[test]
#[ignore="real read-only per-phase fetch profile, isolated Space only"]
fn focused_fetch_phase_profile() {
    assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");
    let label=std::env::var("PROFILE79_LABEL").unwrap();
    let eligible_fast=true; // BENCH_ELIGIBLE_FAST
    let indices=vec![
      ("claude",HistoryIndex::for_files(crate::file_history::FileProvider::Claude,"/Users/m/.claude".into()).unwrap()),
      ("codex",HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap()),
      ("opencode",HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap()),
    ];
    let mut eligible:std::collections::HashSet<String>=crate::hidden::HiddenSessions::load_default().unwrap().list().into_iter().map(|r|r.id).collect();
    for (_,i) in &indices {for row in i.file_sessions().unwrap(){eligible.insert(row.id);}}
    assert_eq!(eligible.len(),15315);
    let mut cases=Vec::new();
    for trial in 0..4 {
      for needle in ["lead","archiv lic","error","the"] {
       for fast in [true,false] {
        for mode in ["solo","concurrent"] {
         let variants=if trial%2==0{[true,false]}else{[false,true]};
         for instrumented in variants {
          let epoch=Instant::now();let mut records=Vec::new();
          if mode=="solo" {
            lower_worker_priority();
            let searchers:Vec<_>=indices.iter().map(|(_,i)|{let t=Instant::now();let s=i.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();(s,t.elapsed().as_secs_f64()*1000.0)}).collect();
            for pass in 0..4 {
              let mut pending=Vec::new();
              for ((provider,index),(searcher,open_ms)) in indices.iter().zip(&searchers) {
                let start_ms=epoch.elapsed().as_secs_f64()*1000.0;
                let p=bench79_core(index,searcher,needle,fast,instrumented,&eligible,eligible_fast);
                let end_ms=epoch.elapsed().as_secs_f64()*1000.0;
                pending.push((p,*provider,*open_ms,start_ms,end_ms));
              }
              for (p,provider,open_ms,start_ms,end_ms) in pending {records.push(bench79_json(p,provider,pass,open_ms,start_ms,end_ms));}
            }
          } else {
            let barrier=std::sync::Barrier::new(3);
            let groups=std::thread::scope(|scope| {
              let mut handles=Vec::new();
              for (provider,index) in &indices {
                let barrier=&barrier;let eligible=&eligible;
                handles.push(scope.spawn(move|| {
                  lower_worker_priority();
                  let t=Instant::now();let searcher=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();let open_ms=t.elapsed().as_secs_f64()*1000.0;
                  let mut rows=Vec::new();
                  for pass in 0..4 {
                    barrier.wait();let start_ms=epoch.elapsed().as_secs_f64()*1000.0;
                    let p=bench79_core(index,&searcher,needle,fast,instrumented,eligible,eligible_fast);
                    let end_ms=epoch.elapsed().as_secs_f64()*1000.0;barrier.wait();
                    // Signature/JSON work cannot compete with another provider's timed read.
                    rows.push(bench79_json(p,provider,pass,open_ms,start_ms,end_ms));
                  }
                  rows
                }));
              }
              handles.into_iter().map(|h|h.join().unwrap()).collect::<Vec<_>>()
            });
            for group in groups{records.extend(group);}
          }
          cases.push(serde_json::json!({"trial":trial,"query":needle,"phase":if fast{"fast"}else{"deep"},"mode":mode,"instrumented":instrumented,"records":records}));
         }
        }
       }
      }
    }
    // Exact row/hit equality between timed replica and the uninstrumented real function.
    let mut controls:std::collections::BTreeMap<String,(String,String)>=std::collections::BTreeMap::new();
    for case in &cases {for r in case["records"].as_array().unwrap(){
      let key=format!("{}|{}|{}|{}|{}|{}",case["trial"],case["query"],case["phase"],case["mode"],r["provider"],r["pass"]);
      let sig=(r["ids_sha256"].as_str().unwrap().to_owned(),r["hits_sha256"].as_str().unwrap().to_owned());
      if let Some(previous)=controls.insert(key.clone(),sig.clone()){assert_eq!(previous,sig,"instrumentation changed results {key}");}
    }}
    let out=serde_json::json!({"label":label,"eligible_fast":eligible_fast,"trials":4,"warm_calls_per_connection":3,"eligible_ids":eligible.len(),"read_only":true,"note":"Direct SQL fetch; bypass worker row caches/35ms idle/streaming. Fresh connection for every trial/query/phase/mode/control group. Warm calls reuse that connection. OS cache not flushed. Solo/concurrent timed stages include real query selection, SQLite step, row copies, ASCII lowercase and rank. Instrumented replica validated against uninstrumented actual fetch_rows by exact IDs and hit metadata. No UI/catalog/f633 application measurement.","cases":cases});
    std::fs::write(format!("/home/cua/bench/results/{label}.json"),serde_json::to_vec_pretty(&out).unwrap()).unwrap();
    println!("PROFILE79 saved {label}");
}

#[test]
#[ignore="small native mmap config sweep on full read-only indices"]
fn focused_mmap_sweep() {
    assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");
    let label=std::env::var("PROFILE79_LABEL").unwrap();
    let indices=vec![
      ("codex",HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap()),
      ("opencode",HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap())
    ];
    let eligible=std::collections::HashSet::new();let mut records=Vec::new();lower_worker_priority();
    for trial in 0..3 {
      let configs:[i64;4]=[0,268435456,1073741824,2147483648];
      for at in 0..4 {
       let requested=configs[(at+trial)%4];
       for (provider,index) in &indices {
        for needle in ["lead","archiv lic","error","the"] {
         let t=Instant::now();let searcher=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();
         searcher.db.execute_batch(&format!("PRAGMA mmap_size={requested};")).unwrap();
         let actual:i64=searcher.db.query_row("PRAGMA mmap_size",[],|r|r.get(0)).unwrap();
         let cache:i64=searcher.db.query_row("PRAGMA cache_size",[],|r|r.get(0)).unwrap();
         let open_ms=t.elapsed().as_secs_f64()*1000.0;
         for pass in 0..4 {
          let p=bench79_core(index,&searcher,needle,false,false,&eligible,false);
          use sha2::{Digest,Sha256};
          let mut payload=Sha256::new();
          for row in &p.rows {payload.update(serde_json::to_vec(&(row.id,&row.root,&row.text,row.created_ms)).unwrap());}
          let payload_hash=format!("{:x}",payload.finalize());
          let mut r=bench79_json(p,provider,pass,open_ms,0.0,0.0);
          r["trial"]=trial.into();r["query"]=needle.into();r["mmap_requested"]=requested.into();r["mmap_actual"]=actual.into();r["cache_size_pragma"]=cache.into();r["payload_sha256"]=payload_hash.into();
          records.push(r);
         }
        }
       }
      }
    }
    let mut signatures:std::collections::BTreeMap<String,(String,String,String)>=std::collections::BTreeMap::new();
    for r in &records {
      let key=format!("{}|{}",r["provider"],r["query"]);
      let sig=(r["ids_sha256"].as_str().unwrap().to_owned(),r["hits_sha256"].as_str().unwrap().to_owned(),r["payload_sha256"].as_str().unwrap().to_owned());
      if let Some(old)=signatures.insert(key.clone(),sig.clone()){assert_eq!(old,sig,"mmap changed payload/results {key}");}
    }
    let out=serde_json::json!({"label":label,"instrumented":false,"read_only":true,"trials":3,"warm_calls_per_connection":3,"vfs_read_counts":null,"vfs_read_note":"Not exposed; SQLite db_status cache misses are recorded and are not syscall/VFS counts.","note":"Same native actual fetch_rows LIKE query, full3k depth and rank. Fresh SQLite connection for every trial/config/provider/query, then3 warm calls. OS cache not flushed. Config order rotates. Payload/ID/hit signatures exactly identical across configs. No worker/GUI/WAL-cancellation test.","records":records});
    std::fs::write(format!("/home/cua/bench/results/{label}.json"),serde_json::to_vec_pretty(&out).unwrap()).unwrap();
    println!("MMAP79 saved {label}");
}

#[test]
#[ignore="persistent reader warm-newneedle mmap distinction"]
fn focused_mmap_persistent_needles() {
    assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");
    let indices=vec![
      ("codex",HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap()),
      ("opencode",HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap())
    ];
    let mut records=Vec::new();let eligible=std::collections::HashSet::new();lower_worker_priority();
    for trial in 0..3 {
      let configs=[0i64,268435456,1073741824,2147483648];
      for at in 0..4 {
       let requested=configs[(at+trial)%4];
       for (provider,index) in &indices {
        let t=Instant::now();let searcher=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();
        searcher.db.execute_batch(&format!("PRAGMA mmap_size={requested};")).unwrap();
        let actual:i64=searcher.db.query_row("PRAGMA mmap_size",[],|r|r.get(0)).unwrap();let open_ms=t.elapsed().as_secs_f64()*1000.0;
        let _seed=bench79_core(index,&searcher,"session",false,false,&eligible,false);
        let words=["lead","archiv lic","error","the"];
        for round in 0..4 {
         for pos in 0..4 {
          let needle=words[(pos+trial)%4];
          let p=bench79_core(index,&searcher,needle,false,false,&eligible,false);
          use sha2::{Digest,Sha256};let mut payload=Sha256::new();
          for row in &p.rows {payload.update(serde_json::to_vec(&(row.id,&row.root,&row.text,row.created_ms)).unwrap());}
          let mut r=bench79_json(p,provider,round,open_ms,0.0,0.0);
          r["trial"]=trial.into();r["query"]=needle.into();r["phase"]=if round==0{"new_needle_existing_connection"}else{"repeat_same_connection"}.into();r["position"]=pos.into();r["mmap_requested"]=requested.into();r["mmap_actual"]=actual.into();r["payload_sha256"]=format!("{:x}",payload.finalize()).into();records.push(r);
         }
        }
       }
      }
    }
    let mut signatures:std::collections::BTreeMap<String,(String,String,String)>=std::collections::BTreeMap::new();
    for r in &records {let key=format!("{}|{}",r["provider"],r["query"]);let sig=(r["ids_sha256"].as_str().unwrap().to_owned(),r["hits_sha256"].as_str().unwrap().to_owned(),r["payload_sha256"].as_str().unwrap().to_owned());if let Some(old)=signatures.insert(key.clone(),sig.clone()){assert_eq!(old,sig,"persistent reader parity {key}");}}
    let out=serde_json::json!({"candidate":"79b170c","instrumented":false,"read_only":true,"cache_size_kib":131072,"trials":3,"seed_needle":"session","note":"One configured reader per provider/config/trial, seed session query excluded from results; each of4 new needles first requested on this already-used reader, then3repeat cycles. Query/config order rotates. No worker row-cache or memo. OS cache warm, no drop. Exact row/hit/payload signatures checked across allconfigs/rounds.","records":records});
    std::fs::write("/home/cua/bench/results/mmap79-persistent-new.json",serde_json::to_vec_pretty(&out).unwrap()).unwrap();println!("MMAP79 persistent saved");
}
