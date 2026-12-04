import pathlib,subprocess,tarfile,hashlib,json
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');manifest={}
files=['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/lib.rs','src/main.rs','src/bench_arc.rs'];scripts=['build_app_arcpure.py','app_arcpure.py','arcpure_runtime.py','arcpure_gate_observer.py','app_native.py','metadata_observers.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py','job_app_arcpure.py']
with tarfile.open(tmp/'app-arcpure-stage.tar','w')as t:
 for arm,commit in [('base','190af1f20dd0326439e01b175e9dcec51e42ff3e'),('candidate','ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7')]:
  root=pathlib.Path('/Users/m/Code/agentview-app-arcpure-'+arm);arc=tmp/('app-arcpure-'+arm+'-source.tar');subprocess.check_call(['git','archive',commit,'-o',str(arc)],cwd=root);t.add(arc,arcname=arc.name)
  for f in files:t.add(root/f,arcname=arm+'/'+f);manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
  (D/('app-arcpure-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--']+files,cwd=root))
 for f in scripts:t.add(D/f,arcname='harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-arcpure-sources.json').write_text(json.dumps(manifest,indent=2))
(D/'unpack_app_arcpure.py').write_text('''import pathlib,tarfile,shutil,hashlib,json
h=pathlib.Path('/home/cua');s=h/'app-arcpure-stage';s.mkdir(exist_ok=False)
with tarfile.open(h/'app-arcpure-stage.tar')as t:t.extractall(s)
for arm in ['base','candidate']:
 r=h/('app-arcpure-'+arm);r.mkdir(exist_ok=False)
 with tarfile.open(s/('app-arcpure-'+arm+'-source.tar'))as t:t.extractall(r)
 for f in (s/arm).rglob('*'):
  if f.is_file():p=r/f.relative_to(s/arm);p.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(f,p)
m=json.load(open(h/'app-arcpure-sources.json'))
for key,want in m.items():
 arm,f=key.split('/',1);p=s/key if arm=='harness'else h/('app-arcpure-'+arm)/f
 assert hashlib.sha256(p.read_bytes()).hexdigest()==want,key
print('all exact190/ef6 sources and identical harness hashes verified')
''')
