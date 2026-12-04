// Only diagnostic builds call this toggle/helper.
static MAT_RAW:AtomicBool=AtomicBool::new(false);
pub(super) fn mat_raw()->bool{MAT_RAW.load(Ordering::Relaxed)}
fn mat_prefix_bytes(bytes:&[u8])->&[u8]{
 let quick=bytes.len().min(20_000);let first=&bytes[..quick];
 if first.is_ascii(){return &first[..first.iter().position(|&b|b==0).unwrap_or(first.len())];}
 let(mut pos,mut count)=(0usize,0usize);
 while pos<bytes.len()&&bytes[pos]!=0&&count<20_000{let lead=bytes[pos];pos+=1;if lead>=0xC0{while pos<bytes.len()&&(bytes[pos]&0xC0)==0x80{pos+=1;}}count+=1;}
 &bytes[..pos]
}
pub(super) fn mat_text<'a>(row:&'a rusqlite::Row<'_>)->rusqlite::Result<(&'a str,usize)>{let value=row.get_ref(2)?;let rusqlite::types::ValueRef::Text(bytes)=value else{return Err(rusqlite::Error::InvalidColumnType(2,"text".into(),value.data_type()));};let prefix=if mat_raw(){mat_prefix_bytes(bytes)}else{bytes};let text=std::str::from_utf8(prefix).map_err(|e|rusqlite::Error::FromSqlConversionFailure(2,rusqlite::types::Type::Text,Box::new(e)))?;Ok((text,bytes.len()))}
fn mat_fixtures(){let db=rusqlite::Connection::open_in_memory().unwrap();let mut examples:Vec<(&str,Vec<u8>)>=vec![("ascii",b"lead hello".to_vec()),("empty",vec![]),("NUL",b"lead\0after NUL".to_vec()),("multibyte","é汉🙂".repeat(10001).into_bytes()),("boundary-ascii",[vec![b'a';19999],"🙂tail".as_bytes().to_vec()].concat()),("boundary-utf8",["é".repeat(20000).into_bytes(),vec![0xFF,0x80]].concat()),("invalid-after-ascii-prefix",[vec![b'a';20000],vec![0xFF]].concat()),("invalid-before-prefix",vec![0xFF,b'a']),("NUL-before-invalid",vec![b'a',0,0xFF]),("malformed-skip",vec![0xC0,0x80,0x80,b'x'])];
 for(name,bytes)in examples.drain(..){let expected:Vec<u8>=db.query_row("SELECT CAST(substr(CAST(?1 AS TEXT),1,20000) AS BLOB)",[&bytes],|r|r.get(0)).unwrap();let actual=mat_prefix_bytes(&bytes);assert_eq!(actual,expected,"{name}");assert_eq!(std::str::from_utf8(actual).is_ok(),std::str::from_utf8(&expected).is_ok(),"{name}");}
 let text="a".repeat(20001)+" lead archiv lic";let count:i64=db.query_row("SELECT count(*) FROM (SELECT substr(x,1,20000) AS shown FROM (SELECT ?1 AS x) WHERE x LIKE '%lead%' AND x LIKE '%archiv%' AND x LIKE '%lic%' LIMIT 3000)",[text],|r|r.get(0)).unwrap();assert_eq!(count,1,"full-text predicate must precede prefix projection/limit");
}
#[test]
fn materialize_prefix_fixtures(){mat_fixtures();}
#[test]
#[ignore="one bounded original-SQL versus raw-prefix real-data pair"]
fn materialize_ff4_real(){
 mat_fixtures();let mut records=Vec::new();
 let indices=[("codex",HistoryIndex::for_files(crate::file_history::FileProvider::Codex,"/Users/m/.codex".into()).unwrap()),("opencode",HistoryIndex::for_source("/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db".into()).unwrap())];
 for(qi,q)in ["lead","archiv lic"].iter().enumerate(){for(pi,(provider,index))in indices.iter().enumerate(){let baseline=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();let raw=index.open_searcher(Arc::new(AtomicBool::new(false))).unwrap();for pass in ["fresh","repeat"]{let variants=if(qi+pi)%2==0{[false,true]}else{[true,false]};for is_raw in variants{MAT_RAW.store(is_raw,Ordering::Relaxed);bf_set(true);let searcher=if is_raw{&raw}else{&baseline};let mut matches=BTreeMap::new();let mut rows=0;use sha2::{Digest,Sha256};let mut digest=Sha256::new();let started=Instant::now();let result=index.scan_rows_resuming(searcher,q,3000,&||started.elapsed()>Duration::from_secs(12),&mut|row|{rows+=1;digest.update(serde_json::to_vec(&(row.id,&row.root,&row.text,&row.lower,row.created_ms)).unwrap());digest.update([0]);index.rank_row(&mut matches,row,q);false},None).unwrap().unwrap();assert!(result.rows.is_empty());let wall=started.elapsed().as_secs_f64()*1000.0;let tuples:Vec<_>=matches.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();let signature=format!("{:x}",Sha256::digest(serde_json::to_vec(&tuples).unwrap()));let row=serde_json::json!({"query":q,"provider":provider,"pass":pass,"raw":is_raw,"wall_ms":wall,"rows":rows,"ordered_rows_signature":format!("{:x}",digest.finalize()),"full_metadata_snippet_signature":signature,"matches":matches.len(),"phases":bf_records()});println!("MATERIALIZE {} {} {} raw={} wall={}",q,provider,pass,is_raw,wall);records.push(row);std::fs::write("/home/cua/bench/results/materialize-ff4.json",serde_json::to_vec_pretty(&records).unwrap()).unwrap();bf_set(false);}}}}
 for q in ["lead","archiv lic"]{for provider in ["codex","opencode"]{let group:Vec<_>=records.iter().filter(|r|r["query"]==q&&r["provider"]==provider).collect();assert_eq!(group.len(),4);assert!(group.iter().all(|r|r["ordered_rows_signature"]==group[0]["ordered_rows_signature"]&&r["full_metadata_snippet_signature"]==group[0]["full_metadata_snippet_signature"]));}}
 MAT_RAW.store(false,Ordering::Relaxed);
}
