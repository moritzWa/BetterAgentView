// BENCH ONLY: included inside picker_search::tests. Read-only real indices, no app.
#[test]
#[ignore = "focused real-data worker timing; isolated Space only"]
fn buffersff4_projected() {
    let label = std::env::var("BUFFERS_LABEL").unwrap();
    assert_eq!(std::env::var("HOME").unwrap(), "/home/cua", "Space only");
    let indices = vec![
        HistoryIndex::for_files(crate::file_history::FileProvider::Claude, "/Users/m/.claude".into()).unwrap(),
        HistoryIndex::for_files(crate::file_history::FileProvider::Codex, "/Users/m/.codex".into()).unwrap(),
        HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap(),
    ];
    assert!(indices.iter().all(|i| i.path().exists() && i.uses_v2()));
    let mut eligible: std::collections::HashSet<String> = crate::hidden::HiddenSessions::load_default().unwrap().list().into_iter().map(|r|r.id).collect();
    for index in &indices { for row in index.file_sessions().unwrap() { eligible.insert(row.id); } }
    println!("FOCUS041 inventory={} paths={:?}", eligible.len(), indices.iter().map(|i|i.path()).collect::<Vec<_>>());
    assert_eq!(eligible.len(), 15315, "use the exact full-picker inventory, not all indexed roots");
    let base = ["lead", "archiv lic", "error", "the"];
    let backspace = ["archiv lic", "archiv li", "archiv l", "archiv ", "archiv", "archi", "arch", "arc", "error", "erro", "err", "lead", "lea", "the"];
    fn signature(m: &Matches) -> String {
        use sha2::{Digest,Sha256};
        let tuples: Vec<_> = m.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();
        format!("{:x}",Sha256::digest(serde_json::to_vec(&tuples).unwrap()))
    }
    let mut records = Vec::new();
    let mut finals: std::collections::BTreeMap<String, Matches> = std::collections::BTreeMap::new();
    let mut unique = std::collections::BTreeSet::new();
    for trial in 0..8 {
        let mut search = PickerSearch::start();
        search.set_inventory((1,false), || eligible.clone());
        let mut schedule = Vec::new();
        for at in 0..4 { schedule.push(("first_time", base[(at+trial)%4])); }
        for _ in 0..2 { for q in base { schedule.push(("repeat", q)); } }
        for q in backspace { schedule.push(("backspace", q)); }
        if std::env::var_os("FOCUS041_PROJECTED").is_some() {
            schedule.clear();
            for q in ["archiv", "archivl", "archivli", "archivlic", "archivlich", "archivlicht", "archiv li", "archiv lic", "archiv lich", "archiv licht"] {
                schedule.push(("projected_empty",q));
            }
        }
        for (phase, needle) in schedule {
            // Force a distinct request if adjacent schedules meet on the same text.
            if search.requested() == Some(needle) { search.cancel(); }
            let started = Instant::now();
            search.request(needle, &indices);
            let mut first = None;
            let mut partials = 0;
            let mut receipt_trace = Vec::new();
            let deadline = started + Duration::from_secs(15);
            let completed = loop {
                assert!(Instant::now() < deadline, "worker timeout {label} {phase} {needle}");
                let answers = search.poll();
                let mut last = None;
                for done in answers {
                    assert_eq!(done.needle, needle);assert!(done.error.is_none(),"projectedunexpectederror{:?}",done.error);
                    partials += 1;
                    receipt_trace.push(serde_json::json!({"elapsed_ms":started.elapsed().as_secs_f64()*1000.0,"complete":done.complete,"matches":done.matches.len(),"eligible_matches":done.matches.keys().filter(|id|eligible.contains(*id)).count(),"claude":done.matches.keys().filter(|id|id.starts_with("claude:")).count(),"codex":done.matches.keys().filter(|id|id.starts_with("codex:")).count(),"opencode":done.matches.keys().filter(|id|id.starts_with("opencode:")).count()}));
                    if first.is_none() && done.matches.keys().any(|id|eligible.contains(id)) {
                        first = Some(started.elapsed().as_secs_f64()*1000.0);
                    }
                    if done.complete { last = Some(done); }
                }
                if let Some(done) = last { break done; }
                std::thread::sleep(Duration::from_micros(200));
            };
            let complete_ms = started.elapsed().as_secs_f64()*1000.0;
            let count_eligible = completed.matches.keys().filter(|id|eligible.contains(*id)).count();
            records.push(serde_json::json!({"trial":trial,"phase":phase,"query":needle,"first_meaningful_eligible_ms":first,"complete_ms":complete_ms,"messages":partials,"receipt_trace":receipt_trace,"complete_eligible_count":count_eligible,"complete_count":completed.matches.len(),"final_signature":signature(&completed.matches)}));
            unique.insert(needle.to_owned());
            finals.insert(needle.to_owned(), completed.matches);
        }
    }
    // Truth collection is outside every latency interval, with separate read-only connections.
    let flag = Arc::new(AtomicBool::new(false));
    let searchers: Vec<_> = indices.iter().map(|i|i.open_searcher(flag.clone()).unwrap()).collect();
    let mut correctness = Vec::new();
    let order = |m: &Matches| {
        let mut v: Vec<_> = m.iter().filter(|(id,_)|eligible.contains(*id)).collect();
        v.sort_by(|a,b|a.1.rank().cmp(&b.1.rank()).then(b.1.created_ms.cmp(&a.1.created_ms)).then(a.0.cmp(b.0)));
        v.iter().take(10).map(|(id,_)|(*id).clone()).collect::<Vec<_>>()
    };
    for q in unique {
        let mut expected = Matches::new();
        for (index, searcher) in indices.iter().zip(&searchers) {
            let mut found = Matches::new();
            index.fetch_rows(searcher, &q, 3000, &||false, &mut |row| { index.rank_row(&mut found,row,&q.trim().to_ascii_lowercase()); false }).unwrap().unwrap();
            merge(&mut expected,found);
        }
        let found = &finals[&q];
        let missing = expected.keys().filter(|id|!found.contains_key(*id)).count();
        let extra = found.keys().filter(|id|!expected.contains_key(*id)).count();
        let rank_diff = expected.iter().filter(|(id,hit)|found.get(*id).map_or(true,|other|other.rank()!=hit.rank() || other.created_ms!=hit.created_ms || other.snippet!=hit.snippet)).count();
        correctness.push(serde_json::json!({"query":q,"expected_count":expected.len(),"expected_signature":signature(&expected),"all_receipts_match_expected":records.iter().filter(|r|r["query"].as_str()==Some(q.as_str())).all(|r|r["final_signature"].as_str()==Some(signature(&expected).as_str())),"complete_count":found.len(),"missing":missing,"extra":extra,"rank_or_recency_diff":rank_diff,"top10_equal":order(found)==order(&expected),"expected_top10":order(&expected),"actual_top10":order(found)}));
    }
    let result = serde_json::json!({"label":label,"worker_only":true,"eligible_count":eligible.len(),"provider_order":["claude","codex","opencode"],"fresh_workers":8,"note":"OS cache warm; one worker per trial retains all provider connections/caches. First-time is first request of each needle in that worker, not a cached prefix or prior same needle. Repeats and isolated backspaces separated. Not UI frame timings; inventory and truth work outside latency.","records":records,"correctness":correctness});
    std::fs::write(format!("/home/cua/bench/results/{label}.json"), serde_json::to_vec_pretty(&result).unwrap()).unwrap();
    println!("FOCUS041 saved {label}");
}
