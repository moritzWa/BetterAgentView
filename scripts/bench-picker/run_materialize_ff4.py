import subprocess,os,pathlib
R=pathlib.Path('/home/cua/bench/results');env=dict(os.environ,AGENTVIEW_PERF_LOG=str(R/'perf-materialize-ff4.log'))
for name,ignored in [('materialize_prefix_fixtures',False),('materialize_ff4_real',True)]:
 p=subprocess.run(['/home/cua/bin-materialize-ff4/agentview-tests',name,'--nocapture','--test-threads=1']+(['--ignored']if ignored else []),env=env,capture_output=True,text=True,timeout=180);(R/('materialize-ff4-'+name+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
