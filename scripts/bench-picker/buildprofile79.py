import os,subprocess,json,pathlib,shutil,hashlib
out={}
for variant in ['old','new']:
 root=pathlib.Path('/home/cua/focused79-'+variant)
 env=dict(os.environ,CARGO_TARGET_DIR='/home/cua/target-focused79',CARGO_BUILD_JOBS='2')
 (root/'src/lib.rs').touch()
 p=subprocess.run(['cargo','test','--release','--lib','--no-run','--message-format=json'],cwd=root,env=env,text=True,capture_output=True)
 pathlib.Path('/home/cua/bench/results/profile79-build-'+variant+'.log').write_text(p.stdout+'\n'+p.stderr)
 print(p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
 artifacts=[json.loads(l) for l in p.stdout.splitlines() if l.startswith('{')]
 bins=[a['executable'] for a in artifacts if a.get('reason')=='compiler-artifact' and a.get('executable') and a['profile']['test']]
 assert len(bins)==1,bins
 dest='/home/cua/bin-focused79/'+'profile-'+variant+'-tests';shutil.copy2(bins[0],dest)
 out[variant]=dict(binary=dest,sha256=hashlib.sha256(open(dest,'rb').read()).hexdigest())
 print(out[variant],flush=True)
pathlib.Path('/home/cua/bench/results/profile79-build.json').write_text(json.dumps(out,indent=1))
