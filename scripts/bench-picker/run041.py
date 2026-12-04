import os,subprocess,json,pathlib,time
R=pathlib.Path('/home/cua/bench/results')
# All timed worker/typing runs precede correctness reads; no concurrent build/probe.
for phase,test in [('worker','focused041_worker_benchmark'),('projected','focused041_worker_benchmark'),('typing','focused041_typing'),('recall','focused041_recall')]:
 for variant in (['old','new'] if phase in ['worker','recall'] else ['new','old']):
  label='focus041-'+variant
  if phase=='projected':label+='-projected'
  env=dict(os.environ,FOCUS041_LABEL=label,AGENTVIEW_PERF_LOG='/home/cua/bench/perf-'+label+'-'+phase+'.log')
  if phase=='projected':env['FOCUS041_PROJECTED']='1'
  print('BEGIN',phase,variant,time.time(),flush=True)
  p=subprocess.run(['/home/cua/bin-focused041/'+variant+'-tests',test,'--ignored','--nocapture','--test-threads=1'],env=env,text=True,capture_output=True,timeout=650)
  (R/(label+'-'+phase+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
  if p.returncode:raise SystemExit(p.returncode)
