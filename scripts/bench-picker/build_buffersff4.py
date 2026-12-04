import os,subprocess,json,pathlib,shutil,hashlib
R=pathlib.Path('/home/cua/bench/results');out={};dest=pathlib.Path('/home/cua/bin-buffersff4');dest.mkdir(exist_ok=True)
for variant,folder in [('old','buffers6ff'),('new','buffersff4')]:
 root=pathlib.Path('/home/cua/'+folder);env=dict(os.environ,CARGO_TARGET_DIR='/home/cua/target-focused79',CARGO_BUILD_JOBS='2');(root/'src/lib.rs').touch()
 p=subprocess.run(['cargo','test','--release','--lib','--no-run','--message-format=json'],cwd=root,env=env,text=True,capture_output=True);(R/('buffersff4-build-'+variant+'.log')).write_text(p.stdout+'\n'+p.stderr);print(p.stderr,flush=True)
 if p.returncode:raise SystemExit(p.returncode)
 a=[json.loads(l) for l in p.stdout.splitlines() if l.startswith('{')];bins=[x['executable'] for x in a if x.get('reason')=='compiler-artifact' and x.get('executable') and x['profile']['test']];assert len(bins)==1
 path=dest/(variant+'-tests');shutil.copy2(bins[0],path);out[variant]=dict(binary=str(path),sha256=hashlib.sha256(path.read_bytes()).hexdigest());print(out[variant],flush=True)
(R/'buffersff4-build.json').write_text(json.dumps(out,indent=2))
