import os,pathlib,json,time,hashlib
from app_native import MatchedRun,ProcessSamples
from metadata_observers import SpaceObserver
R=pathlib.Path('/home/cua/bench/results');b=json.load(open(R/'app-uiops-build.json'));records=[]
assert hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256']
for i in range(2):
 label=f'app-uiops-unheld-archiv_lic-r{i}';out=R/(label+'.jsonl');assert not out.exists(), 'no reruns/overwrite';os.environ['AGENTVIEW_BENCH_UIOPS']=str(out)
 for k in list(os.environ):
  if k.startswith('AGENTVIEW_BENCH_')and k not in ['AGENTVIEW_BENCH_UIOPS']:os.environ.pop(k)
 os.environ['AGENTVIEW_BENCH_LATE_ID']=json.load(open(R/'app-native-targets.json'))['archiv lic']['full_id']
 r=None;sampler=None;space=None;failure=None
 try:
  r=MatchedRun(b['binary'],label);sampler=ProcessSamples(r.term.pid);sampler.start();space=SpaceObserver();space.start()
  r.send('archiv lic','archiv lic','paste','fresh-unheld-diagnostic','archiv lic');r.complete(r.keys[-1],limit=15)
  r.finish(dict(build=b,scope='exact190 observer-only; ONEpaste/no navigation/typing/export; full frozen indices; unheld',frames=r.fs,process_samples=sampler.rows,space_cpu_load_samples=space.rows,failure=None))
 except BaseException as e:
  failure=repr(e)
  if r:
   try:r.finish(dict(build=b,failure=failure,frames=r.fs))
   except BaseException as finish_error:(R/(label+'-failure.json')).write_text(json.dumps(dict(failure=failure,finish_error=repr(finish_error))))
 finally:
  if sampler:sampler.done=True;sampler.join(timeout=2)
  if space:space.done=True;space.join(timeout=2)
  if r:r.sampler.stop=True;r.sampler.join(timeout=2);r.term.close();r.term.reader.join(timeout=2)
 records.append(dict(label=label,failure=failure,binary_sha256=b['sha256']));(R/'app-uiops-run-order.json').write_text(json.dumps(records,indent=2))
if any(r['failure']for r in records):raise SystemExit('APP failure retained; no repeats')
