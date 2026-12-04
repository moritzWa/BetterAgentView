import json,collections,os
from bench import pct
D=os.path.join(os.path.dirname(__file__),'results')
def med(rows,key):return pct([r[key] for r in rows],50)
def tri(rows,key='total_ms'):
 v=[r[key] for r in rows];return ' / '.join(f'{x:.2f}' for x in [pct(v,50),pct(v,95),max(v)])
lines=['# PROFILE79 detailed tables','','## Direct deep fetch phase medians (milliseconds)','','All rows here are instrumented, warm calls on reused connections. See separate native controls below.','', '| source/provider/query/mode | total | prepare+bind | SQLite step | text String get/copy | ASCII lowercase | visit/rank+stop | meta get | residual/timer | cache hits/misses |','|---|---|---|---|---|---|---|---|---|---|']
profiles={}
for version in ['old','new']:
 d=json.load(open(D+'/profile79-'+version+'.json'));g=collections.defaultdict(list)
 for c in d['cases']:
  for r in c['records']:g[(r['provider'],c['query'],c['phase'],c['mode'],c['instrumented'],r['cache'])].append(r)
 profiles[version]=g
 for (provider,q,phase,mode,inst,cache),rs in g.items():
  if phase!='deep' or not inst or cache!='warm_same_connection' or provider=='claude':continue
  vals=[med(rs,'total_ms'),med(rs,'prepare_ms')+med(rs,'bind_query_ms'),med(rs,'sqlite_step_ms'),med(rs,'text_string_get_copy_ms'),med(rs,'ascii_lowercase_ms'),med(rs,'visit_rank_and_stop_ms'),med(rs,'row_meta_get_ms'),med(rs,'other_and_timer_ms')]
  lines.append(f'| {version}/{provider}/{q}/{mode} | '+' | '.join(f'{v:.3f}' for v in vals)+f" | {med(rs,'sqlite_cache_hits'):.0f}/{med(rs,'sqlite_cache_misses'):.0f} |")
lines+=['','## Native control versus instrumented replica, deep fetch','','First means first query on a fresh SQLite connection, not a cold OS cache. n=4 first and n=12 warm per row. Rows show median milliseconds.','', '| source/provider/query/mode/cache | native original fetch_rows | timed replica |','|---|---|---|']
for version,g in profiles.items():
 for (provider,q,phase,mode,inst,cache),rs in g.items():
  if phase!='deep' or not inst or provider=='claude':continue
  control=g[(provider,q,phase,mode,False,cache)]
  lines.append(f"| {version}/{provider}/{q}/{mode}/{cache} | {med(control,'total_ms'):.3f} | {med(rs,'total_ms'):.3f} |")
lines+=['','## Uninstrumented fast/deep group wall distributions','','Solo read wall includes sequential providers; concurrent is min start to max finish after synchronized start. No connection-open/signature work is included. n=4 first /12warm. p50/p95/max milliseconds.','', '| source/query/phase/mode/cache | read group wall |','|---|---|']
for version in ['old','new']:
 d=json.load(open(D+'/profile79-'+version+'.json'));g=collections.defaultdict(list)
 for c in d['cases']:
  if c['instrumented']:continue
  for pass_ in range(4):
   rs=[r for r in c['records'] if r['pass']==pass_];wall=max(r['end_offset_ms'] for r in rs)-min(r['start_offset_ms'] for r in rs)
   g[(c['query'],c['phase'],c['mode'],'first' if pass_==0 else 'warm')].append(dict(total_ms=wall))
 for key,rs in g.items():lines.append('| '+version+'/'+'/'.join(key)+' | '+tri(rs)+' |')
lines+=['','## First connection versus repeated query mmap sweep','','Actual mmap readback:0,268435456,1073741824,2147418112. Requested2GiB is clamped to2147418112. cache_size=-131072 throughout. n=3first/n=9warm. p50/p95/max milliseconds.','', '| source/provider/query/requested mmap MiB/cache | native fetch | cache hits/misses median |','|---|---|---|']
for version in ['old','new']:
 d=json.load(open(D+'/mmap79-'+version+'.json'));g=collections.defaultdict(list)
 for r in d['records']:g[(r['provider'],r['query'],r['mmap_requested']//1048576,r['cache'])].append(r)
 for key,rs in g.items():lines.append('| '+version+'/'+'/'.join(map(str,key))+' | '+tri(rs)+f" | {med(rs,'sqlite_cache_hits'):.0f}/{med(rs,'sqlite_cache_misses'):.0f} |")
lines+=['','## Candidate persistent reader: new needle versus repeats','','One reader per provider/config/trial, seed session query not timed; four new needles first requested on that reader, followed by three repeat cycles. No worker row caches or memo. n=3 new /9 repeat per row; p50/p95/max milliseconds.','', '| provider/query/requested mmap MiB/phase | native fetch | cache hits/misses median |','|---|---|---|']
d=json.load(open(D+'/mmap79-persistent-new.json'));g=collections.defaultdict(list)
for r in d['records']:g[(r['provider'],r['query'],r['mmap_requested']//1048576,r['phase'])].append(r)
for key,rs in g.items():lines.append('| '+' / '.join(map(str,key))+' | '+tri(rs)+f" | {med(rs,'sqlite_cache_hits'):.0f}/{med(rs,'sqlite_cache_misses'):.0f} |")
open(os.path.join(os.path.dirname(__file__),'PROFILE79_TABLES.md'),'w').write('\n'.join(lines)+'\n')
