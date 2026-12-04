import json,pathlib
D=pathlib.Path(__file__).parent/'results';data=json.load(open(D/'matchverify-ff4.json'));records=data['timed'];oracles=data['payload_oracles'];assert len(records)==16 and len(oracles)==8
out=[];parity=[]
for r in records:
 p=r['phases'];assert len(p)==1;p=p[0];b=p['boundary'];out.append(dict(query=r['query'],provider=r['provider'],pass_=r['pass'],variant='match-native-verify' if r['raw'] else 'immutable-ff4-SQL',outer_wall_ms=r['wall_ms'],provider_wall_ms=p['total_ms'],step_wall_ms=p['sqlite_step_ms'],verify_ms=p['verify_ms'],copy_prefix_ms=p['text_copy_ms'],lower_ms=p['ascii_lower_ms'],rank_ms=p['rank_ms'],thread_cpu_ms=b['provider_thread_cpu_ms'],posting_rows=p['sql_rows'],verified_rows=p['verified_rows'],rejected_rows=p['rejected_rows'],sql_text_bytes=p['sql_text_bytes'],prefix_text_bytes=p['prefix_text_bytes'],statement_work=p['statements'],cache_hits=p['cache_hits'],cache_misses=p['cache_misses'],io=b['thread_io_delta'],rusage=b['rusage_minflt_majflt_nvcsw_nivcsw'],schedstat=b['schedstat_runtime_wait_ns_slices']))
for q in ['lead','archiv lic']:
 for provider in ['codex','opencode']:
  g=[r for r in records if r['query']==q and r['provider']==provider];o=[r for r in oracles if r['query']==q and r['provider']==provider];assert len({r['ordered_ids_signature'] for r in g})==1;assert len({r['full_metadata_snippet_signature'] for r in g})==1;assert len({r['ordered_payload_signature'] for r in o})==1;parity.append(dict(query=q,provider=provider,all_timed_ID_metadata_snippet_and_untimed_payload_pass=True))
(D/'matchverify-ff4-analysis.json').write_text(json.dumps(dict(rows=out,parity=parity,all_parity_pass=True),indent=2))
for r in out:print(r['query'],r['provider'],r['pass_'],r['variant'],'total',round(r['outer_wall_ms'],2),'step',round(r['step_wall_ms'],2),'verify',round(r['verify_ms'],2),'CPU',r['thread_cpu_ms'],'posting/verified',r['posting_rows'],r['verified_rows'])
