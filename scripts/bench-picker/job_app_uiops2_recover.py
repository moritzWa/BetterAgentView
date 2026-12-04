import subprocess,pathlib,tarfile,json,hashlib
R=pathlib.Path('/home/cua/bench/results');h=pathlib.Path('/home/cua/app-uiops2-stage/harness');b=json.load(open(R/'app-uiops2-build.json'))
assert b['sha256']=='d1a29e32dc142ce92fceb19ced34f10e0fdd812d61ebb46e7bdd099d39813c09'
assert hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256']
m=json.load(open('/home/cua/app-uiops2-recapture-hashes.json'))
for f,v in m.items():assert hashlib.sha256((h/f).read_bytes()).hexdigest()==v,f
def indices():return {str(p):dict(size=p.stat().st_size,mtime_ns=p.stat().st_mtime_ns)for p in pathlib.Path('/home/cua/.local/state/agentview').glob('*history-search*.db')}
status=dict(before=indices(),binary_sha256=b['sha256'],builds=0,recapture_launches=2)
try:subprocess.check_call(['python3',str(h/'app_uiops2_recover.py')],timeout=75)
finally:
 status['after']=indices();status['unchanged']=status['before']==status['after'];status['binary_unchanged']=hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256'];(R/'app-uiops2exit-index-receipt.json').write_text(json.dumps(status,indent=2))
 with tarfile.open('/home/cua/app-uiops2exit-evidence.tar','w')as t:
  for p in sorted(R.glob('*app-uiops2exit*')):
   if p.is_file():t.add(p,arcname=p.name)
 assert status['unchanged']and status['binary_unchanged']
