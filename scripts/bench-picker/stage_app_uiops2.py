import pathlib,subprocess,tarfile,json,hashlib
D=pathlib.Path(__file__).parent;tmp=pathlib.Path('/private/var/folders/n9/hr809bk55vb2tm653_tkg7m00000gn/T/opencode');root=pathlib.Path('/Users/m/Code/agentview-app-uiops2');arc=tmp/'app-uiops2-source.tar';subprocess.check_call(['git','archive','190af1f20dd0326439e01b175e9dcec51e42ff3e','-o',str(arc)],cwd=root)
files=['src/app.rs','src/terminal.rs','src/history_index.rs','src/adapters/opencode.rs','src/lib.rs','src/main.rs','src/bench_uiops2.rs'];scripts=['build_app_uiops2.py','job_app_uiops2.py','app_uiops2.py','app_native.py','metadata_observers.py','bench.py','fix4.py','measure_next.py','measure6ff.py','navigation_next.py'];m={}
with tarfile.open(tmp/'app-uiops2-stage.tar','w')as t:
 t.add(arc,arcname=arc.name)
 for f in files:t.add(root/f,arcname='source/'+f);m['source/'+f]=hashlib.sha256((root/f).read_bytes()).hexdigest()
 for f in scripts:t.add(D/f,arcname='harness/'+f);m['harness/'+f]=hashlib.sha256((D/f).read_bytes()).hexdigest()
(D/'results/app-uiops2-sources.json').write_text(json.dumps(m,indent=2));(D/'app-uiops2-hooks.patch').write_bytes(subprocess.check_output(['git','diff','--']+files,cwd=root));(D/'unpack_app_uiops2.py').write_text('''import pathlib,tarfile,shutil,hashlib,json
h=pathlib.Path('/home/cua');s=h/'app-uiops2-stage';s.mkdir(exist_ok=False)
with tarfile.open(h/'app-uiops2-stage.tar')as t:t.extractall(s)
r=h/'app-uiops2';r.mkdir(exist_ok=False)
with tarfile.open(s/'app-uiops2-source.tar')as t:t.extractall(r)
for f in (s/'source').rglob('*'):
 if f.is_file():p=r/f.relative_to(s/'source');p.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(f,p)
m=json.load(open(h/'app-uiops2-sources.json'))
for k,want in m.items():
 p=r/k[7:]if k.startswith('source/')else s/k
 assert hashlib.sha256(p.read_bytes()).hexdigest()==want,k
print('all exact190 source/harness hashes verified')
''')
