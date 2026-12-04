import json,pathlib
D=pathlib.Path(__file__).parent/'results';records=json.load(open(D/'materialize-ff4.json'));assert len(records)==16
out=[]
for r in records:
 p=r['phases'];assert len(p)==1;p=p[0];b=p['boundary'];out.append(dict(query=r['query'],provider=r['provider'],pass_=r['pass'],raw=r['raw'],outer_wall_ms=r['wall_ms'],provider_wall_ms=p['total_ms'],step_wall_ms=p['sqlite_step_ms'],provider_thread_cpu_ms=b['provider_thread_cpu_ms'],sql_rows=p['sql_rows'],sql_text_bytes=p['sql_text_bytes'],prefix_text_bytes=p['prefix_text_bytes'],copy_ms=p['text_copy_ms'],lower_ms=p['ascii_lower_ms'],rank_ms=p['rank_ms'],statement_work=p['statements'],cache_hits=p['cache_hits'],cache_misses=p['cache_misses'],io=b['thread_io_delta'],rusage=b['rusage_minflt_majflt_nvcsw_nivcsw'],schedstat=b['schedstat_runtime_wait_ns_slices'],ordered_rows_signature=r['ordered_rows_signature'],full_signature=r['full_metadata_snippet_signature']))
parity=[]
for q in ['lead','archiv lic']:
 for provider in ['codex','opencode']:
  g=[r for r in records if r['query']==q and r['provider']==provider];ok=len({r['ordered_rows_signature'] for r in g})==1 and len({r['full_metadata_snippet_signature'] for r in g})==1;assert ok;parity.append(dict(query=q,provider=provider,all_four_pass=ok))
(D/'materialize-ff4-analysis.json').write_text(json.dumps(dict(rows=out,parity=parity,all_parity_pass=True),indent=2))
for r in out:print(r['query'],r['provider'],r['pass_'],'raw',r['raw'],'step',round(r['step_wall_ms'],2),'CPU',r['provider_thread_cpu_ms'],'sqlbytes',r['sql_text_bytes'],'prefixbytes',r['prefix_text_bytes'])
