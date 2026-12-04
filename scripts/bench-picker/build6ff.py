import os,subprocess,json,pathlib,shutil,hashlib
root=pathlib.Path('/home/cua/correctness6ff');R=pathlib.Path('/home/cua/bench/results');dest=pathlib.Path('/home/cua/bin-correctness6ff');dest.mkdir(exist_ok=True)
env=dict(os.environ,CARGO_TARGET_DIR='/home/cua/target-focused79',CARGO_BUILD_JOBS='2');(root/'src/lib.rs').touch();out={}
for label,args in [('tests',['test','--lib','--no-run']),('app',['build','--bin','agentview'])]:
 p=subprocess.run(['cargo']+args+['--release','--message-format=json'],cwd=root,env=env,text=True,capture_output=True);(R/('correctness6ff-build-'+label+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
 artifacts=[json.loads(l) for l in p.stdout.splitlines() if l.startswith('{')];bins=[x['executable'] for x in artifacts if x.get('reason')=='compiler-artifact' and x.get('executable')];assert len(bins)==1,bins
 path=dest/('agentview-tests' if label=='tests' else 'agentview');shutil.copy2(bins[0],path);out[label]=dict(binary=str(path),sha256=hashlib.sha256(path.read_bytes()).hexdigest());print(out[label],flush=True)
(R/'correctness6ff-build.json').write_text(json.dumps(out,indent=2))
