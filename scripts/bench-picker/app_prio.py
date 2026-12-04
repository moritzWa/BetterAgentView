import os,pathlib,json,time,hashlib
from arcpure_runtime import Run
R=pathlib.Path('/home/cua/bench/results');build=json.load(open(R/'app-prio-build.json'));records=[]
for i,arm in enumerate(['base','global','base','global']):
 repeat=i//2;label=f'app-prio-{arm}-r{repeat}';b=build[arm];assert hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256'];assert not(R/(label+'.json')).exists(),'no duplicate case'
 for k in list(os.environ):
  if k.startswith('AGENTVIEW_BENCH_'):os.environ.pop(k)
 out=R/(label+'-priority.json');assert not out.exists();os.environ['AGENTVIEW_BENCH_PRIO_OUT']=str(out)
 os.environ['AGENTVIEW_BENCH_LATE_ID']=json.load(open(R/'app-native-targets.json'))['archiv lic']['full_id'];r=None;failure=None
 try:
  r=Run(b['binary'],label);key=r.send('archiv lic','archiv lic','paste','fresh-unheld-priority-diagnostic','archiv lic');r.complete(key,limit=15);r.exported();r.idle(.1)
  r.finish(dict(identity=dict(arm=arm,repeat=repeat,commit='ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7',**b),query='archiv lic',failure=None,scope='priority-only scratch, final historyquery unchanged; one paste, no typing/nav/migration/matrix; pure observer + identical coarse worker CPU/priority boundaries'))
  p=json.load(open(out));assert p['lost']==0 and p['unpublished']==0,('incomplete phase capture',p['lost'],p['unpublished'])
 except BaseException as e:
  failure=repr(e)
  if r:
   try:r.shutting_down=True;r.finish(dict(identity=dict(arm=arm,repeat=repeat,**b),query='archiv lic',failure=failure))
   except BaseException:
    try:r.abort()
    except BaseException:pass
  (R/(label+'-failure.json')).write_text(json.dumps(dict(failure=failure,arm=arm,repeat=repeat),indent=2))
 finally:
  for prefix in ['stderr','perf']:
   src=pathlib.Path('/home/cua/bench')/(prefix+'-'+label+('.txt'if prefix=='stderr'else'.log'))
   if src.exists():
    import shutil;shutil.copy2(src,R/src.name)
 records.append(dict(label=label,arm=arm,repeat=repeat,failure=failure));(R/'app-prio-run-order.json').write_text(json.dumps(records,indent=2))
if any(r['failure']for r in records):raise SystemExit('priority diagnostic failure retained; no extra APP cases')
