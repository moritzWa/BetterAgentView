import subprocess,pathlib,tarfile,os,json
h=pathlib.Path('/home/cua/app-uiops2-stage/harness');R=pathlib.Path('/home/cua/bench/results')
# Assert read-only frozen index size and mtime before/after, no backfill.
def indices():return {str(p):dict(size=p.stat().st_size,mtime_ns=p.stat().st_mtime_ns)for p in pathlib.Path('/home/cua/.local/state/agentview').glob('*history-search*.db')}
before=indices();status=dict(before=before)
try:
 subprocess.check_call(['python3',str(h/'build_app_uiops2.py')],timeout=420)
 subprocess.check_call(['python3',str(h/'app_uiops2.py')],timeout=75)
finally:
 status['after']=indices();status['unchanged']=status['before']==status['after'];(R/'app-uiops2-index-receipt.json').write_text(json.dumps(status,indent=2))
 with tarfile.open('/home/cua/app-uiops2-evidence.tar','w')as t:
  for p in sorted(R.glob('*app-uiops2*')):
   if p.is_file():t.add(p,arcname=p.name)
 if not status['unchanged']:raise RuntimeError('index stat changed')
