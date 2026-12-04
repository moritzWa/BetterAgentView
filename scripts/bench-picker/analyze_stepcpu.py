import json,pathlib
D=pathlib.Path(__file__).parent/'results';allrows=[]
for v in ['old','new']:
 records=json.load(open(D/('stepcpu-'+v+'.json')))
 for r in records:
  for p in r['phases']:
   wall=p['total_ms'];step=p['sqlite_step_ms'];b=p['boundary'];cpu=b['provider_thread_cpu_ms'];sched=b['schedstat_runtime_wait_ns_slices'];u=b['rusage_minflt_majflt_nvcsw_nivcsw'];stmt=p['statements'];row=dict(variant=v,pass_=r['pass'],provider=pathlib.Path(p['path']).name,limit=p['limit'],visited=p['visited_rows'],retained=p['retained_rows'],wall_ms=wall,step_wall_ms=step,provider_cpu_ms=cpu,step_cpu_quantized_envelope_ms=[max(0,cpu-20-(wall-step)),min(step,cpu+20)] if cpu is not None else None,rusage=u,schedstat=sched,io=b['thread_io_delta'],vm_step=sum(s['vm_step'] for s in stmt),fullscan_step=sum(s['fullscan_step'] for s in stmt),sort=sum(s['sort'] for s in stmt),statement_count=len(stmt),cache_hits=p['cache_hits'],cache_misses=p['cache_misses'],nonstep_wall_ms=wall-step);allrows.append(row)
assert len({r['signature'] for v in ['old','new'] for r in json.load(open(D/('stepcpu-'+v+'.json')))})==1
(D/'stepcpu-analysis.json').write_text(json.dumps(dict(rows=allrows,all_signatures_equal=True,note='CPU boundary includes copy/lower/rank and counter-read overhead, not exact SQLite CPU. Envelope uses a deliberately conservative +/-20ms allowance for observed 10ms CPU quantization, then total wall minus aggregated step wall. Not exact SQLite CPU. schedstat/IO are sandbox-exposed counters, zero is not absence of physical paging.'),indent=2))
for r in allrows:
 if r['limit']==3000:print(r)
