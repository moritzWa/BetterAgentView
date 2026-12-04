import pathlib,os,subprocess,json,hashlib,shutil
R=pathlib.Path('/home/cua/bench/results');root=pathlib.Path('/home/cua/app-threadcpu');env=dict(os.environ,CARGO_TARGET_DIR='/home/cua/target-focused79',CARGO_BUILD_JOBS='2');(root/'src/lib.rs').touch()
p=subprocess.run(['cargo','build','--release','--bin','agentview','--message-format=json'],cwd=root,env=env,capture_output=True,text=True,timeout=360);(R/'app-threadcpu-build.log').write_text(p.stdout+'\n'+p.stderr);print(p.stderr,flush=True)
if p.returncode:raise SystemExit(p.returncode)
artifacts=[json.loads(l)for l in p.stdout.splitlines()if l.startswith('{')];bins=[v for v in artifacts if v.get('reason')=='compiler-artifact'and v.get('executable')];assert len(bins)==1;dest=pathlib.Path('/home/cua/bin-app-threadcpu');dest.mkdir(exist_ok=True);b=dest/'agentview';shutil.copy2(bins[0]['executable'],b)
def cmd(args):
 p=subprocess.run(args,capture_output=True,text=True,timeout=15,cwd=root,env=env);return dict(code=p.returncode,output=p.stdout+p.stderr)
v=dict(binary=str(b),sha256=hashlib.sha256(b.read_bytes()).hexdigest(),cargo_artifact_profile=bins[0]['profile'],rustc=cmd(['rustc','-vV']),uname=cmd(['uname','-m']),elf=cmd(['readelf','-h',str(b)]),debugsections=cmd(['readelf','-S',str(b)]),symbol_probe=cmd(['sh','-c','nm -C '+str(b)+' | grep -E "PickerInventorySeed::prepare|cached_inventory|picker_label_haystack|bench_thread_cpu|__rust_alloc" | head -35']),cargo_config=cmd(['sh','-c','for f in .cargo/config .cargo/config.toml /home/cua/.cargo/config /home/cua/.cargo/config.toml; do if test -f "$f"; then echo "$f"; cat "$f"; fi; done']),build_env={k:v for k,v in env.items()if k.startswith(('RUST','CARGO'))})
(R/'app-threadcpu-build.json').write_text(json.dumps(v,indent=2));print(json.dumps(v,indent=2),flush=True)
