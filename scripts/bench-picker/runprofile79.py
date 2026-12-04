import os,subprocess,pathlib,sys
R=pathlib.Path('/home/cua/bench/results')
for kind,test in [('mmap79','focused_mmap_sweep'),('profile79','focused_fetch_phase_profile')]:
 if len(sys.argv)>1 and kind!=sys.argv[1]:continue
 for variant in ['old','new']:
  label=kind+'-'+variant
  env=dict(os.environ,PROFILE79_LABEL=label,AGENTVIEW_PERF_LOG='off')
  p=subprocess.run(['/home/cua/bin-focused79/profile-'+variant+'-tests',test,'--ignored','--nocapture','--test-threads=1'],env=env,text=True,capture_output=True)
  (R/(label+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
  if p.returncode:raise SystemExit(p.returncode)
