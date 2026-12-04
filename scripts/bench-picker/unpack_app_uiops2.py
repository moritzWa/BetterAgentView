import pathlib,tarfile,shutil,hashlib,json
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
