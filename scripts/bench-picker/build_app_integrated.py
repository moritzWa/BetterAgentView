import pathlib,os,subprocess,json,hashlib,shutil,argparse
p=argparse.ArgumentParser();p.add_argument('arms',nargs='+',choices=['baseline','integrated']);a=p.parse_args();R=pathlib.Path('/home/cua/bench/results');out=json.load(open(R/'app-integrated-build.json'))if(R/'app-integrated-build.json').exists()else{}
for arm in a.arms:
 root=pathlib.Path('/home/cua/app-integrated-'+arm);dest=pathlib.Path('/home/cua/bin-app-integrated-'+arm);dest.mkdir(exist_ok=True);env=dict(os.environ,CARGO_TARGET_DIR='/home/cua/target-focused79',CARGO_BUILD_JOBS='2');(root/'src/lib.rs').touch()
 proc=subprocess.run(['cargo','build','--release','--bin','agentview','--message-format=json'],cwd=root,env=env,capture_output=True,text=True,timeout=300);(R/('app-integrated-build-'+arm+'.log')).write_text(proc.stdout+'\n'+proc.stderr);print(proc.stderr,flush=True)
 if proc.returncode:raise SystemExit(proc.returncode)
 artifacts=[json.loads(l)for l in proc.stdout.splitlines()if l.startswith('{')];bins=[v['executable']for v in artifacts if v.get('reason')=='compiler-artifact'and v.get('executable')];assert len(bins)==1;binary=dest/'agentview';shutil.copy2(bins[0],binary);out[arm]=dict(binary=str(binary),sha256=hashlib.sha256(binary.read_bytes()).hexdigest());(R/'app-integrated-build.json').write_text(json.dumps(out,indent=2));print(arm,out[arm],flush=True)
