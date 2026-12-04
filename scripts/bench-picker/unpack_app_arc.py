import pathlib,tarfile,shutil,hashlib,json
h=pathlib.Path('/home/cua');s=h/'app-arc-stage';s.mkdir(exist_ok=False)
with tarfile.open(h/'app-arc-stage.tar')as t:t.extractall(s)
for arm in ['base','candidate']:
 r=h/('app-arc-'+arm);r.mkdir(exist_ok=False)
 with tarfile.open(s/('app-arc-'+arm+'-source.tar'))as t:t.extractall(r)
 for f in (s/arm).rglob('*'):
  if f.is_file():p=r/f.relative_to(s/arm);p.parent.mkdir(exist_ok=True,parents=True);shutil.copy2(f,p)
m=json.load(open(h/'app-arc-sources.json'))
for key,want in m.items():
 arm,f=key.split('/',1);p=s/key if arm=='harness'else h/('app-arc-'+arm)/f
 assert hashlib.sha256(p.read_bytes()).hexdigest()==want,key
print('all exact190/ef6 sources and identical harness hashes verified')
