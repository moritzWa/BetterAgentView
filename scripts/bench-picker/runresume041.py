import os,subprocess,pathlib
R=pathlib.Path('/home/cua/bench/results')
for test,label in [('resume041_worker_timeline','resume041-worker-lead'),('resume041_direct','resume041-direct')]:
 env=dict(os.environ,AGENTVIEW_PERF_LOG='/home/cua/bench/perf-'+label+'.log')
 p=subprocess.run(['/home/cua/bin-focused041/resume041-tests',test,'--ignored','--nocapture','--test-threads=1'],env=env,text=True,capture_output=True,timeout=240)
 (R/(label+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
