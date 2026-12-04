import pathlib,subprocess,tarfile,hashlib,json
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');manifest={}
files=['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/lib.rs','src/main.rs','src/bench_arc.rs','src/picker_search.rs'];scripts=['build_app_preview.py','app_preview.py','preview_runtime.py','preview_held.py','arcpure_gate_observer.py','app_native.py','metadata_observers.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py','job_app_preview.py']
with tarfile.open(tmp/'app-preview-stage.tar','w')as t:
 for arm,commit in [('base','ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7'),('candidate','9d6d43f312fc00506992f6ed21633c66195ec9a6')]:
  root=pathlib.Path('/Users/m/Code/agentview-app-preview-'+arm);arc=tmp/('app-preview-'+arm+'-source.tar');subprocess.check_call(['git','archive',commit,'-o',str(arc)],cwd=root);t.add(arc,arcname=arc.name)
  for f in files:t.add(root/f,arcname=arm+'/'+f);manifest[arm+'/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
  (D/('app-preview-'+arm+'-hooks.patch')).write_bytes(subprocess.check_output(['git','diff','--']+files,cwd=root))
 for f in scripts:t.add(D/f,arcname='harness/'+f);manifest['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-preview-sources.json').write_text(json.dumps(manifest,indent=2))
(D/'unpack_app_preview.py').write_text('''import pathlib,tarfile,shutil,hashlib,json
h=pathlib.Path('/home/cua');s=h/'app-preview-stage';s.mkdir(exist_ok=False)
with tarfile.open(h/'app-preview-stage.tar')as t:t.extractall(s)
for arm in ['base','candidate']:
 r=h/('app-preview-'+arm);r.mkdir(exist_ok=False)
 with tarfile.open(s/('app-preview-'+arm+'-source.tar'))as t:t.extractall(r)
 for f in (s/arm).rglob('*'):
  if f.is_file():p=r/f.relative_to(s/arm);p.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(f,p)
m=json.load(open(h/'app-preview-sources.json'))
for key,want in m.items():
 arm,f=key.split('/',1);p=s/key if arm=='harness'else h/('app-preview-'+arm)/f
 assert hashlib.sha256(p.read_bytes()).hexdigest()==want,key
print('all exact ef6/9d6 sources and identical harness hashes verified')
''')
