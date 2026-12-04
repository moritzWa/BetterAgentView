#!/usr/bin/env python3
"""Read-only full-v2 candidate SQL probe, no app/refresh/index copy. Python SQLite, not Rust timings."""
import sqlite3,time,json,hashlib,os,resource
from pathlib import Path
ROOT=Path('/home/cua/.local/state/agentview')
CASES={'lead':['lead'],'archiv lic':['archiv','lic'],'error':['error'],'the':['the']}
DBS={'opencode':'history-search-v2-49ae3dbe0efe6393.db','codex':'codex-history-search-v2-e40aabef3a78e99e.db'}
LIMIT=3000;REPEATS=12
out=dict(sqlite_version=sqlite3.sqlite_version,limit=LIMIT,repeats=REPEATS,cases=[],note='Warm repeated read-only queries. No cache drops, copies or index changes. Full fetch includes Python sqlite materialization; construction is separate Python lowercase + tuple allocation, not Rust rank_row.')
for provider,name in DBS.items():
 path=ROOT/name;db=sqlite3.connect('file:'+str(path)+'?mode=ro',uri=True)
 db.execute('PRAGMA query_only=1');db.execute('PRAGMA cache_size=-131072');db.execute('PRAGMA busy_timeout=50')
 deadline=time.monotonic()+240;db.set_progress_handler(lambda:int(time.monotonic()>deadline),1000)
 for needle,terms in CASES.items():
  grams=sorted({t[i:i+3] for t in terms for i in range(len(t)-2)})
  match=' AND '.join('"'+g.replace('"','""')+'"' for g in grams)
  base=' FROM messages_fts f JOIN documents d ON d.id=f.rowid WHERE '
  order=' ORDER BY f.rowid DESC LIMIT ?'
  like=base+' AND '.join('f.text LIKE ?' for _ in terms)+order
  verified=base+'messages_fts MATCH ? AND '+' AND '.join('instr(lower(d.text), ?) > 0' for _ in terms)+order
  variants={'like':(like,['%'+t+'%' for t in terms]+[LIMIT]),'andgrams_verified':(verified,[match]+terms+[LIMIT])}
  case=dict(provider=provider,path=str(path),query=needle,terms=terms,match=match,projections={})
  for projection in ['ids','full']:
   select='SELECT d.id' if projection=='ids' else 'SELECT d.id,d.root,substr(d.text,1,20000),COALESCE(d.created_ms,0)'
   data={v:dict(sql=select+sql,params=params,plan=db.execute('EXPLAIN QUERY PLAN '+select+sql,params).fetchall(),samples=[]) for v,(sql,params) in variants.items()}
   # One warm-up of each route, followed by alternated-order paired samples.
   for rep in range(-1,REPEATS):
    names=['like','andgrams_verified'] if rep%2==0 else ['andgrams_verified','like']
    for variant in names:
     spec=data[variant];t0=time.perf_counter_ns();cur=db.execute(spec['sql'],spec['params']);t1=time.perf_counter_ns();rows=cur.fetchall();t2=time.perf_counter_ns()
     ids=[r[0] for r in rows];assert ids==sorted(ids,reverse=True)
     if projection=='full':
      built=[(r[0],r[1],r[2],r[2].lower(),r[3]) for r in rows]
     t3=time.perf_counter_ns()
     if rep>=0:
      spec['samples'].append(dict(repeat=rep,execute_ms=(t1-t0)/1e6,fetch_remaining_ms=(t2-t1)/1e6,total_fetch_ms=(t2-t0)/1e6,construction_ms=(t3-t2)/1e6))
      if 'ids' not in spec:
       spec['ids']=ids;spec['ids_sha256']=hashlib.sha256(json.dumps(ids,separators=(',',':')).encode()).hexdigest();spec['row_count']=len(ids)
       if projection=='full':spec['text_chars']=sum(len(r[2]) for r in rows)
      else:assert spec['ids']==ids,'unstable row order within variant'
     if projection=='full':del built
     del rows
   case['projections'][projection]=data
   case[projection+'_ids_equal']=data['like']['ids']==data['andgrams_verified']['ids']
  case['ids_vs_full_equal']=all(case['projections']['ids'][v]['ids']==case['projections']['full'][v]['ids'] for v in variants)
  out['cases'].append(case)
 db.close()
out['max_rss_kb']=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
Path('/home/cua/bench/results/sql4.json').write_text(json.dumps(out,indent=1))
print(json.dumps({k:v for k,v in out.items() if k!='cases'}))
for c in out['cases']:print(c['provider'],c['query'],c['ids_ids_equal'],c['full_ids_equal'],c['ids_vs_full_equal'])
