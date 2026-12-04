import os,subprocess,pathlib
R=pathlib.Path('/home/cua/bench/results');env=dict(os.environ,AGENTVIEW_PERF_LOG=str(R/'perf-nativeworker-ff4.log'))
for name,ignored in [('matchverify_prefix_and_limit_fixtures',False),('nativeworker_ff4_real',True)]:
 p=subprocess.run(['/home/cua/bin-nativeworker-ff4/agentview-tests',name,'--nocapture','--test-threads=1']+(['--ignored']if ignored else []),env=env,text=True,capture_output=True,timeout=120);(R/('nativeworker-ff4-'+name+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
