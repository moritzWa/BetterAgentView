import subprocess,os,pathlib
R=pathlib.Path('/home/cua/bench/results');env=dict(os.environ,AGENTVIEW_PERF_LOG=str(R/'perf-matchverify-ff4.log'))
for name,ignored in [('matchverify_prefix_and_limit_fixtures',False),('matchverify_ff4_real',True)]:
 p=subprocess.run(['/home/cua/bin-matchverify-ff4/agentview-tests',name,'--nocapture','--test-threads=1']+(['--ignored']if ignored else []),env=env,capture_output=True,text=True,timeout=180);(R/('matchverify-ff4-'+name+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
