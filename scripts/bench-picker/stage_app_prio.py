import pathlib,subprocess,tarfile,hashlib,json
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');manifest={}
files=['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/lib.rs','src/main.rs','src/picker_search.rs','src/bench_arc.rs','src/bench_prio.rs'];scripts=['build_app_prio.py','app_prio.py','arcpure_runtime.py','arcpure_gate_observer.py','app_native.py','metadata_observers.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py','job_app_prio.py']
with tarfile.open(tmp/'app-prio-stage.tar','w')as t:
 for arm,commit in [('base','ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7'),('global','ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7')]:
  root=pathlib.Path('/Users/m/Code/agentview-app-prio-'+arm);arc=tmp/('app-prio-'+arm+'-source.tar');subprocess.check_call(['git','archive',commit,'-o',str(arc)],cwd=root);t.add(arc,arcname=arc.name)
  for f in files:t.add(root/f,arcname=arm+'/'+f);manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
  (D/('app-prio-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--']+files,cwd=root))
 for f in scripts:t.add(D/f,arcname='harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-prio-sources.json').write_text(json.dumps(manifest,indent=2))
(D/'unpack_app_prio.py').write_text('''import pathlib,tarfile,shutil,hashlib,json
h=pathlib.Path('/home/cua');s=h/'app-prio-stage';s.mkdir(exist_ok=False)
with tarfile.open(h/'app-prio-stage.tar')as t:t.extractall(s)
for arm in ['base','global']:
 r=h/('app-prio-'+arm);r.mkdir(exist_ok=False)
 with tarfile.open(s/('app-prio-'+arm+'-source.tar'))as t:t.extractall(r)
 for f in (s/arm).rglob('*'):
  if f.is_file():p=r/f.relative_to(s/arm);p.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(f,p)
m=json.load(open(h/'app-prio-sources.json'))
for key,want in m.items():
 arm,f=key.split('/',1);p=s/key if arm=='harness'else h/('app-prio-'+arm)/f
 assert hashlib.sha256(p.read_bytes()).hexdigest()==want,key
print('all exact ef6/ef6 sources and identical harness hashes verified')
''')
