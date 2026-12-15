// Disposable Linux Space only. Copy to src/bin/directory-bench.rs.
// The baseline substitutes ONLY bridge/start.rs from the named baseline commit.
// Supply the same complete, message-free session metadata export for both runs.
#[path = "../bridge/contract.rs"]
mod contract;
#[path = "../bridge/start.rs"]
mod start;
#[path = "../bridge/source.rs"]
mod source;
#[path = "../bridge/start-baseline.rs"]
mod start_baseline;

use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn summary(mut values: Vec<f64>) -> Value {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    json!({"n":n,"p50_ms":values[(n-1)/2],"p95_ms":values[((n as f64*0.95).ceil() as usize)-1],"max_ms":values[n-1]})
}

fn main() -> anyhow::Result<()> {
    assert!(Path::new("/tmp/bav-hidden-e2e-disposable-space").is_file());
    let args: Vec<String> = std::env::args().collect();
    let data: Value = serde_json::from_slice(&std::fs::read(&args[1])?)?;
    let home = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&home)?;
    let mode = &args[3];
    let manifest: Value = serde_json::from_slice(&std::fs::read(&args[4])?)?;
    let remap = |p: &str| {
        if p == "/Users/m" {home.clone()}
        else if let Some(relative) = p.strip_prefix("/Users/m/") {home.join(relative)}
        else {PathBuf::from(p)}
    };
    // Recreate only the directories the read-only host manifest observed.
    // Missing historical worktrees stay missing. Replay filesystem costs are
    // Linux costs, not measurements of the owner's macOS filesystem.
    for canonical in manifest.as_object().unwrap().values().filter_map(Value::as_str) {
        let path=remap(canonical);
        if path.starts_with(&home) {std::fs::create_dir_all(path)?;}
    }
    #[cfg(unix)]
    for (raw,canonical) in manifest.as_object().unwrap() {
        if let Some(canonical)=canonical.as_str() {
            let path=remap(raw); let target=remap(canonical);
            if path.starts_with(&home) && path!=target && !path.exists() {
                if let Some(parent)=path.parent() {std::fs::create_dir_all(parent)?;}
                std::os::unix::fs::symlink(target,path)?;
            }
        }
    }
    let db = Connection::open_in_memory()?;
    let mut rows = BTreeMap::new();
    for table in ["session_v2", "session"] {
        db.execute_batch(&format!("CREATE TABLE {table}(id TEXT PRIMARY KEY,directory TEXT,time_updated INTEGER,time_archived INTEGER)"))?;
        let records = data[table].as_array().unwrap();
        for record in records {
            let path = record["directory"].as_str().map(&remap);
            let id = record["id"].as_str().unwrap();
            let updated = record["time_updated"].as_i64().unwrap();
            let archived = record["time_archived"].as_i64();
            db.execute(&format!("INSERT INTO {table} VALUES (?1,?2,?3,?4)"), rusqlite::params![id,path.as_ref().map(|p|p.to_string_lossy().into_owned()),updated,archived])?;
            // V2 wins over legacy, including its archive state.
            rows.entry(id.to_owned()).or_insert((path,updated,archived));
        }
    }
    let expected: BTreeMap<PathBuf,(i64,i64)> = rows.values().filter(|(_,_,archived)|archived.is_none()).fold(BTreeMap::new(),|mut acc,(path,updated,_)| {
        if let Some(path)=path {if let Ok(path)=start::allowed_directory(path,&home) {let entry=acc.entry(path).or_insert((0,0));entry.0+=1;entry.1=entry.1.max(*updated);}}
        acc
    });
    let inventory = source::owner_directories(&db)?;
    let allowed: BTreeSet<_> = expected.keys().cloned().collect();
    let mut workload: Vec<(&str,String)> = vec![];
    // Exhaust every allowed project's existing launch forms, not selected examples.
    for path in &allowed {
        let relative=path.strip_prefix(&home)?.to_string_lossy();
        workload.extend([("absolute",path.to_string_lossy().into_owned()),("tilde",format!("~/{relative}")),("name",path.file_name().unwrap().to_string_lossy().into_owned()),("case",format!("~/{relative}").to_uppercase())]);
    }
    workload.extend([("no_match","project-that-never-existed-739104".into()),("no_match","~/Code/nonexistent-739104".into()),("ambiguous_or_excluded","opencode".into()),("ambiguous_or_excluded","proj".into())]);
    // The observed permitted metadata has no duplicate allowed basenames.
    // Keep an explicitly supplemental ambiguity fixture, never counted as
    // production metadata or catalog recall, identical in both builds.
    let ambiguous = [home.join("qa/one/directory-bench-shared"),home.join("qa/two/directory-bench-shared")];
    for path in &ambiguous {std::fs::create_dir_all(path)?;}
    workload.push(("ambiguous_fixture","directory-bench-shared".into()));
    let mut samples:BTreeMap<String,Vec<f64>>=BTreeMap::new();
    let mut answers=Vec::new();
    // Warm each exact workload once, then 8 complete passes. Includes fresh DB
    // owner-directories read on every call, as the connector's start path does.
    for pass in 0..9 {
        for (index,(kind,input)) in workload.iter().enumerate() {
          let variants = if mode=="paired" {
              if (pass+index)%2==0 {vec!["baseline","candidate"]} else {vec!["candidate","baseline"]}
          } else {vec![mode.as_str()]};
          let mut paired_answer=None;
          for variant in variants {
            let begin=Instant::now();
            let known=source::owner_directories(&db)?;
            let mut paths:Vec<_>=known.into_values().map(PathBuf::from).collect();
            if *kind=="ambiguous_fixture" {paths.extend(ambiguous.clone());}
            let answer=if mode=="paired" && variant=="baseline" {start_baseline::resolve_directory(input,&home,paths)} else {start::resolve_directory(input,&home,paths)};
            if *kind=="ambiguous_fixture" {assert_eq!(answer,Err("ambiguous_directory"));}
            let elapsed=begin.elapsed().as_secs_f64()*1000.0;
            if let Some(previous)=&paired_answer {assert_eq!(previous,&answer,"existing input changed result: {input}");}
            paired_answer=Some(answer.clone());
            let label=if mode=="paired" {format!("{variant}_{kind}")} else {kind.to_string()};
            if pass>0 {samples.entry(label.clone()).or_default().push(elapsed);}
            if pass==0 {answers.push(json!({"kind":label,"input":input,"result":answer.as_ref().map(|p|p.to_string_lossy().into_owned()).unwrap_or_else(|e|e.to_string())}));}
          }
        }
    }
    let raw_samples=json!(samples);
    let mut output=json!({"mode":mode,"metadata_counts":{"session_v2":data["session_v2"].as_array().unwrap().len(),"session":data["session"].as_array().unwrap().len()},"owner_rows":inventory.len(),"allowed_project_count":allowed.len(),"workload_count":workload.len(),"passes":8,"timings":samples.into_iter().map(|(k,v)|(k,summary(v))).collect::<BTreeMap<_,_>>(),"raw_timings_ms":raw_samples,"answers":answers});
    if mode!="baseline" {
        let mut durations=Vec::new();
        let mut catalog=source::project_catalog(&db,&home)?;
        for _ in 0..30 {let begin=Instant::now();catalog=source::project_catalog(&db,&home)?;durations.push(begin.elapsed().as_secs_f64()*1000.0);}
        let actual:BTreeMap<_,_>=catalog.directories.iter().map(|p|(PathBuf::from(&p.path),(p.session_count,p.last_used_at))).collect();
        assert!(!catalog.partial,"full metadata catalog unexpectedly truncated");
        assert_eq!(actual,expected,"catalog count/recency/recall differs from full inventory");
        output["catalog"]=json!({"timing":summary(durations),"count":actual.len(),"partial":catalog.partial,"full_recall":true});
        let relative:Vec<_>=allowed.iter().map(|p| {let input=p.strip_prefix(&home).unwrap().to_string_lossy().into_owned();let actual=start::resolve_directory(&input,&home,inventory.values().map(PathBuf::from)).unwrap();assert_eq!(&actual,p);input}).collect();
        output["new_relative_forms_verified"]=json!(relative.len());
    }
    println!("{}",serde_json::to_string(&output)?);
    Ok(())
}
