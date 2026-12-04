import os,subprocess,json,pathlib
R=pathlib.Path('/home/cua/bench/results')
for variant in ['old','new']:
 label='focus79-'+variant
 env=dict(os.environ,FOCUS79_LABEL=label,AGENTVIEW_PERF_LOG='/home/cua/bench/perf-'+label+'.log')
 p=subprocess.run(['/home/cua/bin-focused79/'+variant+'-tests','focused_real_worker_benchmark','--ignored','--nocapture','--test-threads=1'],env=env,text=True,capture_output=True)
 (R/(label+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
for variant in ['old','new']:
 for provider,prefix,hash_ in [('claude','claude-','88ccc742ba945d29'),('codex','codex-','e40aabef3a78e99e'),('opencode','','49ae3dbe0efe6393')]:
  label='focus79-eq-'+variant+'-'+provider
  root='/home/cua/.local/state/agentview/'+prefix+'history-search-'
  env=dict(os.environ,AGENTVIEW_BENCH_OLD_DB=root+hash_+'.db',AGENTVIEW_BENCH_V2_DB=root+'v2-'+hash_+'.db',AGENTVIEW_PERF_LOG='/home/cua/bench/perf-'+label+'.log')
  p=subprocess.run(['/home/cua/bin-focused79/'+variant+'-tests','bench_picker_final_equivalence','--ignored','--nocapture','--test-threads=1'],env=env,text=True,capture_output=True)
  (R/(label+'.log')).write_text(p.stdout+'\n'+p.stderr);print(label,p.returncode,flush=True)
  if p.returncode:raise SystemExit(p.returncode)
