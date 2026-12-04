
#[test]
#[ignore="realindex rootcase cancellation throughrollback, read-only"]
fn buffersff4_real_interrupt_rollback(){
 assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");let mut records=Vec::new();
 let indices=vec![("claude",HistoryIndex::for_files(crate::file_history::FileProvider::Claude,"/Users/m/.claude".into()).unwrap()),("codex",HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap()),("opencode",HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap())];
 for (provider,index) in indices{
  let interrupted=Arc::new(AtomicBool::new(false));let searcher=index.open_searcher(interrupted.clone()).unwrap();
  for trial in 0..5{
   let progress=interrupted.clone();searcher.db.progress_handler(1,Some(move||progress.load(Ordering::SeqCst)));
   let mut actual_rows=0;let cancelled=index.scan_rows_resuming(&searcher,"lead",3000,&||false,&mut|_|{actual_rows+=1;interrupted.store(true,Ordering::SeqCst);false},None);
   let autocommit_while_cancelled=searcher.db.is_autocommit();let flag_kept_through_drop=interrupted.load(Ordering::SeqCst);interrupted.store(false,Ordering::SeqCst);
   let cancelled_none=matches!(cancelled,Ok(None));let mut hits=BTreeMap::new();let answer=index.fetch_rows(&searcher,"archiv lic",3000,&||false,&mut|r|{index.rank_row(&mut hits,r,"archiv lic");false});
   let fresh=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();let mut truth=BTreeMap::new();let reference=index.fetch_rows(&fresh,"archiv lic",3000,&||false,&mut|r|{index.rank_row(&mut truth,r,"archiv lic");false}).unwrap().unwrap();
   use sha2::{Digest,Sha256};let sig=|m:&BTreeMap<String,SearchHit>|{let tuples:Vec<_>=m.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();format!("{:x}",Sha256::digest(serde_json::to_vec(&tuples).unwrap()))};
   let rowids=answer.as_ref().ok().and_then(|x|x.as_ref()).map(|f|f.rows.iter().map(|r|r.id).collect::<Vec<_>>());let same_rows=rowids==Some(reference.rows.iter().map(|r|r.id).collect());let same_hits=sig(&hits)==sig(&truth);
   records.push(serde_json::json!({"provider":provider,"trial":trial,"real_rows_before_interrupt":actual_rows,"cancelled_none":cancelled_none,"flag_kept_through_drop":flag_kept_through_drop,"autocommit_while_cancelled":autocommit_while_cancelled,"current_query_ok":answer.as_ref().map_or(false,|f|f.is_some()),"current_query_error":answer.as_ref().err().map(|e|format!("{e:#}")),"current_rows_identical_to_fresh":same_rows,"current_hits_snippets_identical_to_fresh":same_hits,"current_hit_count":hits.len()}));
  }
 }
 let valid=records.iter().all(|r|r["real_rows_before_interrupt"].as_u64().unwrap()>0&&r["cancelled_none"]==true&&r["flag_kept_through_drop"]==true&&r["autocommit_while_cancelled"]==true&&r["current_query_ok"]==true&&r["current_rows_identical_to_fresh"]==true&&r["current_hits_snippets_identical_to_fresh"]==true);
 std::fs::write(format!("/home/cua/bench/results/{}-real-interrupt.json",std::env::var("BUFFERS_LABEL").unwrap()),serde_json::to_vec_pretty(&serde_json::json!({"candidate":"6ff54a7","records":records,"all_pass":valid,"read_only":true,"note":"Actualproductionreaders/fullindices. Progress every1SQLiteoperation;flagsetonlyafterfirstrealrow andheldtrue until fetch returns/drop completes. No mutation. Same retainedreader currentquery comparedagainstfreshreader exactorderedrowIDs/fullmetadata/snippets."})).unwrap()).unwrap();assert!(valid);
}
