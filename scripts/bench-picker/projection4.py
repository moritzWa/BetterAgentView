#!/usr/bin/env python3
"""Read-only projection variants. No source/index changes, no app, no Rust build."""
import sqlite3,time,json,hashlib,os,resource
from pathlib import Path
ROOT=Path('/home/cua/.local/state/agentview')
CASES={'lead':['lead'],'archiv lic':['archiv','lic'],'error':['error'],'the':['the']}
DBS={'opencode':'history-search-v2-49ae3dbe0efe6393.db','codex':'codex-history-search-v2-e40aabef3a78e99e.db'}
REPEATS=12;LIMIT=3000
out=dict(sqlite_version=sqlite3.sqlite_version,repeats=REPEATS,limit=LIMIT,cases=[])
for provider,name in DBS.items():
 path=ROOT/name;db=sqlite3.connect('file:'+str(path)+'?mode=ro',uri=True)
 db.execute('PRAGMA query_only=1');db.execute('PRAGMA cache_size=-131072');db.execute('PRAGMA busy_timeout=50')
 deadline=time.monotonic()+240;db.set_progress_handler(lambda:int(time.monotonic()>deadline),1000)
 for needle,terms in CASES.items():
  tail=' FROM messages_fts f JOIN documents d ON d.id=f.rowid WHERE '+' AND '.join('f.text LIKE ?' for _ in terms)+' ORDER BY f.rowid DESC LIMIT ?'
  params=['%'+t+'%' for t in terms]+[LIMIT]
  variants={}
  for name,expr in [('d_substr','substr(d.text,1,20000)'),('f_substr','substr(f.text,1,20000)'),('d_full','d.text')]:
   sql='SELECT d.id,d.root,'+expr+',COALESCE(d.created_ms,0)'+tail
   variants[name]=dict(sql=sql,params=params,plan=db.execute('EXPLAIN QUERY PLAN '+sql,params).fetchall(),samples=[])
  case=dict(provider=provider,path=str(path),query=needle,terms=terms,variants=variants)
  for rep in range(-1,REPEATS):
   order=['d_substr','f_substr','d_full'];order=order[rep%3:]+order[:rep%3]
   if rep%2:order=order[::-1]
   signatures={};base_payload=None
   for name in order:
    spec=variants[name];t0=time.perf_counter_ns();cur=db.execute(spec['sql'],params);t1=time.perf_counter_ns();rows=cur.fetchall();t2=time.perf_counter_ns()
    ids=[r[0] for r in rows];assert ids==sorted(ids,reverse=True)
    built=[(r[0],r[1],r[2],r[2].lower(),r[3]) for r in rows];t3=time.perf_counter_ns()
    payload_hash=hashlib.sha256()
    for row in rows:
     # All three must return identical first 20,000 characters and metadata.
     payload_hash.update(json.dumps([row[0],row[1],row[2].split(chr(0),1)[0][:20000],row[3]],ensure_ascii=False,separators=(',',':')).encode())
    signatures[name]=payload_hash.hexdigest()
    if rep>=0:
     spec['samples'].append(dict(repeat=rep,execute_ms=(t1-t0)/1e6,fetch_remaining_ms=(t2-t1)/1e6,total_fetch_ms=(t2-t0)/1e6,construction_ms=(t3-t2)/1e6))
     if 'ids' not in spec:
      spec['ids']=ids;spec['row_count']=len(ids);spec['ids_sha256']=hashlib.sha256(json.dumps(ids,separators=(',',':')).encode()).hexdigest();spec['text_chars']=sum(len(r[2]) for r in rows);spec['max_text_chars']=max((len(r[2]) for r in rows),default=0);spec['rows_with_nul']=sum(chr(0) in r[2] for r in rows);spec['normalized_payload_sha256']=signatures[name]
     else:assert spec['ids']==ids
    del built,rows
   assert len(set(signatures.values()))==1,repr((provider,needle,signatures))
  case['ids_equal']=all(v['ids']==variants['d_substr']['ids'] for v in variants.values());case['prefix_payload_equal']=len({v['normalized_payload_sha256'] for v in variants.values()})==1
  out['cases'].append(case)
 db.close()
out['max_rss_kb']=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
Path('/home/cua/bench/results/projection4.json').write_text(json.dumps(out,indent=1))
print(json.dumps({k:v for k,v in out.items() if k!='cases'}))
for c in out['cases']:print(c['provider'],c['query'],c['ids_equal'],c['prefix_payload_equal'])
