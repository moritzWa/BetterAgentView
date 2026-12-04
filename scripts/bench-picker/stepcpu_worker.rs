#[test]
#[ignore="one serialized real-index lead pair with retained-reader controls"]
fn stepcpu_real_lead(){
 assert_eq!(std::env::var("HOME").unwrap(),"/home/cua");
 let indices=vec![HistoryIndex::for_files(crate::file_history::FileProvider::Claude,"/Users/m/.claude".into()).unwrap(),HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap(),HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap()];
 let flag=Arc::new(AtomicBool::new(false));let interrupts=Arc::new(Mutex::new(Vec::new()));let mut states=States::new();let label=std::env::var("STEPCPU_LABEL").unwrap();let mut records=Vec::new();
 for pass in ["fresh-trace","repeat-trace","repeat-off"]{let mut line=String::new();assert!(std::io::stdin().read_line(&mut line).unwrap()>0);assert_eq!(line.trim(),pass);crate::history_index::tests::bf_set(pass!="repeat-off");for state in states.values_mut(){state.caches.clear();}let started=Instant::now();let mut final_matches=Matches::new();let mut fast=Vec::new();for index in &indices{let state=state_for(&mut states,index,&flag,&interrupts).unwrap();let a=fast_answer(index,state,"lead",&||false).unwrap().unwrap();fast.push(a.matches.len());}for index in &indices{let state=state_for(&mut states,index,&flag,&interrupts).unwrap();let a=deep_answer(index,state,"lead",&||false).unwrap().unwrap();merge(&mut final_matches,a.matches);}
 let row=serde_json::json!({"pass":pass,"wall_ms":started.elapsed().as_secs_f64()*1000.0,"phases":crate::history_index::tests::bf_records(),"signature":correctness6ff_sig(&final_matches),"matches":final_matches.len(),"fast_counts":fast});records.push(row);std::fs::write(format!("/home/cua/bench/results/stepcpu-{label}.json"),serde_json::to_vec_pretty(&records).unwrap()).unwrap();println!("STEPCPU_READY {pass}");use std::io::Write;std::io::stdout().flush().unwrap();crate::history_index::tests::bf_set(false);
 }
 assert!(records.iter().all(|r|r["signature"]==records[0]["signature"]));
}
