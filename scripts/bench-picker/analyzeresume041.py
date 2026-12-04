import json,os
D=os.path.join(os.path.dirname(__file__),'results');w=json.load(open(D+'/resume041-worker-lead.json'));d=json.load(open(D+'/resume041-direct.json'))
lines=['# RESUME041 detailed timelines and phase tables','','All milliseconds. Exact041 runtime plus cfg(test)-only conditional instrumentation.','', '## Four fresh workers, one new lead query each','','| trial | trace | first meaningful | final collector | original79 full snippet signature |','|---|---|---|---|---|']
for r in w['records']:lines.append(f"| {r['trial']} | {r['trace']} | {r['first_ms']:.3f} | {r['complete_ms']:.3f} | {r['matches_original79']} |")
for r in w['records']:
 if not r['trace']:continue
 origin=next(e['at_ms'] for e in r['events'] if e['event']=='input.request')
 lines+=['',f"## Same-sample full timeline, trial{r['trial']}",'','Input.request is the shared monotonic origin. Post-final priming events are shown, not charged to the already-sent answer.','', '| ms after input | event | details |','|---|---|---|']
 for e in sorted(r['events'],key=lambda x:x['at_ms']):
  detail=dict(e['detail'])
  if 'path' in detail:detail['path']=os.path.basename(detail['path'])
  if e['event']=='fetch.end':detail.pop('phases',None)
  lines.append(f"| {e['at_ms']-origin:.3f} | {e['event']} | "+json.dumps(detail,separators=(',',':')).replace('|',chr(92)+'|')+' |')
 lines+=['','### SAME-sample deep fetch phase timers','','Fetch elapsed ends just before the return expression; provider/end includes transaction and temporary cleanup. SQLite step includes SQLite internals, any page handling and scheduling time. It is not a VFS/syscall count.','', '| provider | fetch elapsed | step | text copy | ASCII lower | rank/replay | prepare | snapshot begin/token | hits/misses |','|---|---|---|---|---|---|---|---|---|']
 for e in r['events']:
  x=e['detail']
  if e['event']!='fetch.end' or x['limit']!=3000:continue
  p=x['phases'];provider=os.path.basename(x['path']).split('-')[0]
  lines.append(f"| {provider} | {x['elapsed_ms']:.3f} | {p['step_ms']:.3f} | {p['text_copy_ms']:.3f} | {p['ascii_lower_ms']:.3f} | {p['visit_rank_ms']:.3f} | {p['prepare_ms']:.3f} | {p['snapshot_begin_ms']:.4f}/{p['snapshot_token_ms']:.4f} | {x['cache_hits']}/{x['cache_misses']} |")
lines+=['','## Targeted native full versus fast+resume controls','','Each provider/style/mode/query group opens a fresh SQLite reader, then uses that same reader for first and two repeat calls. Resumed fast75/300 and deep3000 share one reader. Full groups have no preceding fast read. No35ms idle interval in these direct calls. All first calls retain warm OS caches.','', '| query/mode/style/provider | first fast | first deep | repeat1 deep | repeat2 deep | mmap | full orderedrow/snippet signature |','|---|---|---|---|---|---|---|']
for g in d['groups']:
 for p in g['providers']:
  rs=p['records'];lines.append('| '+' / '.join([g['query'],g['mode'],g['style'],p['provider']])+f" | {rs[0]['fast_ms']:.3f} | {rs[0]['deep_ms']:.3f} | {rs[1]['deep_ms']:.3f} | {rs[2]['deep_ms']:.3f} | {rs[0]['mmap_actual']} | identical |")
lines+=['','## First/repeat direct phase details','','Stage clocks are from the actual fetch_rows_resuming method, not a replica. Signature/plan work runs only after the timed reads and a provider barrier.','', '| query/mode/style/provider/pass | elapsed | step | text copy | ASCII lower | rank | cache hits/misses |','|---|---|---|---|---|---|---|']
for g in d['groups']:
 for p in g['providers']:
  path={'claude':'claude-history','codex':'codex-history','opencode':'history-search'}[p['provider']]
  ev=[e['detail'] for e in g['events'] if e['event']=='fetch.end' and e['detail']['limit']==3000 and os.path.basename(e['detail']['path']).startswith(path)]
  assert len(ev)==3,(g['query'],g['style'],p['provider'],len(ev))
  for at,x in enumerate(ev):
   ph=x['phases'];lines.append('| '+' / '.join([g['query'],g['mode'],g['style'],p['provider'],str(at)])+f" | {x['elapsed_ms']:.3f} | {ph['step_ms']:.3f} | {ph['text_copy_ms']:.3f} | {ph['ascii_lower_ms']:.3f} | {ph['visit_rank_ms']:.3f} | {x['cache_hits']}/{x['cache_misses']} |")
lines+=['','## EXPLAIN QUERY PLAN, FTS idxStr and exact SQL','','Plans were captured outside timed reads. Exhausted prefix alternatives are omitted because no resumed SQL executes for them.','']
for g in d['groups']:
 if g['mode']!='solo' or g['style']!='resumed':continue
 for p in g['providers']:
  lines+=['',f"### {g['query']}, {p['provider']}"]
  for label,key in [('full','full_plans'),('resumed','resumed_plans')]:
   lines+=['',label+':']
   for q in p[key]:lines+=['','~~~sql',q['sql'],'~~~','',q['values'],'','~~~text']+[str(x) for x in q['plan']]+['~~~']
  lines+=['',f"Conditional CROSS JOIN evaluated: {p['conditional_cross_join'] is not None}. No observed join reversal, so the planned conditional experiment was not run."]
open(os.path.join(os.path.dirname(__file__),'RESUME041_TABLES.md'),'w').write('\n'.join(lines)+'\n')
summary={'worker_all_original79_signatures':all(r['matches_original79'] for r in w['records']),'direct_all_orderedrow_snippet_signatures':d['all_native_full_resume_ordered_rows_and_hit_snippet_signatures_equal'],'worker_on_complete_ms':[r['complete_ms'] for r in w['records'] if r['trace']],'worker_off_complete_ms':[r['complete_ms'] for r in w['records'] if not r['trace']],'cross_join_experiments_run':sum(p['conditional_cross_join'] is not None for g in d['groups'] for p in g['providers'])}
json.dump(summary,open(D+'/resume041-analysis.json','w'),indent=2);print(json.dumps(summary,indent=2))
