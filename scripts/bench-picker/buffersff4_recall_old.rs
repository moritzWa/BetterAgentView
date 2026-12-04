
#[test]
#[ignore="bounded real-data96-pattern full parity signatures"]
fn buffersff4_recall() {
 assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");lower_worker_priority();
 let label=std::env::var("BUFFERS_LABEL").unwrap();let manifest:serde_json::Value=serde_json::from_slice(&std::fs::read("/home/cua/bench-picker4/recall-patterns-next79.json").unwrap()).unwrap();
 let indices=vec![("claude",HistoryIndex::for_files(crate::file_history::FileProvider::Claude,"/Users/m/.claude".into()).unwrap()),("codex",HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap()),("opencode",HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap())];
 let mut records=Vec::new();let out=format!("/home/cua/bench/results/{label}-recall.json");
 for (provider,index) in indices {for schema in ["legacy","v2"] {
  let index=if schema=="legacy"{HistoryIndex{path:index.legacy.clone().unwrap(),legacy:None,..index.clone()}}else{index.clone()};
  let searcher=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();assert_eq!(searcher.is_v2(),schema=="v2");
  for pattern in manifest["patterns"].as_array().unwrap(){
   let needle=pattern["query"].as_str().unwrap();let lowered=needle.trim().to_ascii_lowercase();let mut found=BTreeMap::new();let started=Instant::now();let deadline=started+Duration::from_secs(12);
   let result=index.fetch_rows(&searcher,needle,3000,&||Instant::now()>deadline,&mut|row|{index.rank_row(&mut found,row,&lowered);false});
   let status=match &result {Ok(Some(_))=>"done",Ok(None)=>"cancelled_timeout",Err(_)=>"error"};
   let mut stream_hits=BTreeMap::new();let mut stream_ids=Vec::new();let stream_result=index.fetch_rows_resuming(&searcher,needle,3000,&||Instant::now()>deadline,&mut|row|{stream_ids.push(row.id);index.rank_row(&mut stream_hits,row,&lowered);false},None);
   let stream_status=match stream_result {Ok(Some(_))=>"done",Ok(None)=>"cancelled_timeout",Err(_)=>"error"};
   let full_ids=result.as_ref().ok().and_then(|r|r.as_ref()).map(|r|r.rows.iter().map(|r|r.id).collect::<Vec<_>>()).unwrap_or_default();
   use sha2::{Digest,Sha256};let hash=|v:&serde_json::Value|format!("{:x}",Sha256::digest(serde_json::to_vec(v).unwrap()));
   let tuples:Vec<_>=found.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();
   let mut ordered:Vec<_>=found.iter().collect();ordered.sort_by(|a,b|a.1.rank().cmp(&b.1.rank()).then(b.1.created_ms.cmp(&a.1.created_ms)).then(a.0.cmp(b.0)));let ids:Vec<_>=ordered.iter().map(|(id,_)|(*id).clone()).collect();
   let stream_tuples:Vec<_>=stream_hits.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();
   records.push(serde_json::json!({"stream_status":stream_status,"stream_full_ids_equal":stream_ids==full_ids,"stream_full_metadata_snippets_equal":stream_tuples==tuples,"ordered_candidate_ids_signature":hash(&serde_json::to_value(&full_ids).unwrap()),"provider":provider,"schema":schema,"query":needle,"family":pattern["family"],"status":status,"elapsed_ms":started.elapsed().as_secs_f64()*1000.0,"count":found.len(),"full_metadata_snippet_signature":hash(&serde_json::to_value(&tuples).unwrap()),"id_set_signature":hash(&serde_json::to_value(found.keys().collect::<Vec<_>>()).unwrap()),"full_order_signature":hash(&serde_json::to_value(&ids).unwrap()),"top10":ids.iter().take(10).collect::<Vec<_>>()}));
   std::fs::write(&out,serde_json::to_vec_pretty(&serde_json::json!({"label":label,"depth":3000,"manifest_sha256":manifest["queries_sha256"],"records":records,"finished":false})).unwrap()).unwrap();
  }
 }}
 std::fs::write(&out,serde_json::to_vec_pretty(&serde_json::json!({"label":label,"depth":3000,"manifest_sha256":manifest["queries_sha256"],"records":records,"finished":true})).unwrap()).unwrap();
}
