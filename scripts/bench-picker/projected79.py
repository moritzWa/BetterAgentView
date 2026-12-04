import os,subprocess,json,pathlib,shutil,hashlib
root=pathlib.Path('/home/cua/focused79-new');R=pathlib.Path('/home/cua/bench/results')
env=dict(os.environ,CARGO_TARGET_DIR='/home/cua/target-focused79',CARGO_BUILD_JOBS='2')
(root/'src/lib.rs').touch()
p=subprocess.run(['cargo','test','--release','--lib','--no-run','--message-format=json'],cwd=root,env=env,text=True,capture_output=True)
(R/'build79-projected.log').write_text(p.stdout+'\n'+p.stderr);print(p.stderr,flush=True)
if p.returncode:raise SystemExit(p.returncode)
a=[json.loads(l) for l in p.stdout.splitlines() if l.startswith('{')]
bins=[x['executable'] for x in a if x.get('reason')=='compiler-artifact' and x.get('executable') and x['profile']['test']];assert len(bins)==1
binary='/home/cua/bin-focused79/projected-tests';shutil.copy2(bins[0],binary)
(R/'build79-projected.json').write_text(json.dumps(dict(binary=binary,sha256=hashlib.sha256(open(binary,'rb').read()).hexdigest()),indent=1))
env.update(FOCUS79_PROJECTED='1',FOCUS79_LABEL='focus79-projected',AGENTVIEW_PERF_LOG='/home/cua/bench/perf-focus79-projected.log')
p=subprocess.run([binary,'focused_real_worker_benchmark','--ignored','--nocapture','--test-threads=1'],env=env,text=True,capture_output=True)
(R/'focus79-projected.log').write_text(p.stdout+'\n'+p.stderr);print(p.stdout,p.stderr,flush=True)
raise SystemExit(p.returncode)
