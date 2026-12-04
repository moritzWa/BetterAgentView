import os,subprocess,pathlib
R=pathlib.Path('/home/cua/bench/results');env=dict(os.environ,AGENTVIEW_PERF_LOG=str(R/'perf-covering-ff4.log'))
for name in ['covering_full_corpus_build','covering_ff4_real']:
 if pathlib.Path('/home/cua/bench/covering-abort').exists():raise RuntimeError('disk reserve guard aborted')
 p=subprocess.run(['/home/cua/bin-covering-ff4/agentview-tests',name,'--ignored','--nocapture','--test-threads=1'],env=env,text=True,capture_output=True,timeout=900);(R/('covering-ff4-'+name+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
