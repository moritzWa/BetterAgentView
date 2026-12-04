import pathlib,tarfile,shutil,hashlib,json
h=pathlib.Path('/home/cua');s=h/'app-threadcpu-stage';s.mkdir(exist_ok=True)
with tarfile.open(h/'app-threadcpu-stage.tar')as t:t.extractall(s)
r=h/'app-threadcpu';r.mkdir(exist_ok=True)
with tarfile.open(s/'app-threadcpu-source.tar')as t:t.extractall(r)
for f in (s/'source').rglob('*'):
 if f.is_file():p=r/f.relative_to(s/'source');p.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(f,p)
m=json.load(open(h/'app-threadcpu-sources.json'))
for k,want in m.items():
 p=r/k[7:]if k.startswith('source/')else s/k
 assert hashlib.sha256(p.read_bytes()).hexdigest()==want,k
print('all exact source/harness hashes verified')
