import os,pathlib,json,time,hashlib
from types import SimpleNamespace
import bench
from app_native import ProcessSamples
from metadata_observers import SpaceObserver
R=pathlib.Path('/home/cua/bench/results');b=json.load(open(R/'app-uiops2-build.json'));records=[]
assert hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256']
for i in range(2):
 label=f'app-uiops2exit-unheld-archiv_lic-r{i}';rawpath=R/(label+'-boundaries.json');summary=R/(label+'-dump.json');assert not rawpath.exists(),'no reruns'
 for k in list(os.environ):
  if k.startswith('AGENTVIEW_BENCH_'):os.environ.pop(k)
 os.environ['AGENTVIEW_BENCH_UIOPS2']=str(rawpath);os.environ['AGENTVIEW_BENCH_UIOPS2_SUMMARY']=str(summary)
 term=None;sampler=None;space=None;failure=None;screens=[];last=None;data=dict(label=label,build=b,scope='ONE paste; exactly two fresh APP launches; no typing/nav/export; native Stdout; all diagnostic serialization after measurement and dashboard exit')
 try:
  term,perf,_,wall=bench.launch(SimpleNamespace(binary=b['binary'],label=label,cols=160,rows=50,tmux=False));data.update(pid=term.pid,launch_wall_ms=wall)
  sampler=ProcessSamples(term.pid);sampler.start();space=SpaceObserver();space.start()
  bench.wait_for(term,'describe a task',120);data['popup_key_ms']=time.time_ns()/1e6;term.send('C-g');bench.wait_for(term,'find session',30)
  data['input_ms']=time.time_ns()/1e6;term.send('archiv lic',literal=True);deadline=time.monotonic()+2
  while time.monotonic()<deadline:
   screen=term.screen();p=bench.popup(screen)
   if p and p!=last:screens.append(dict(t_ms=time.time_ns()/1e6,rows=p[0],text=p[1],screen=screen));last=p
   time.sleep(.001)
  data['measurement_end_ms']=time.time_ns()/1e6
  # Normal app exit. No dump request or diagnostic file IO during measurement.
  end=time.monotonic()+5;sent=0;next_escape=time.monotonic()
  while time.monotonic()<end:
   pid,status=os.waitpid(term.pid,os.WNOHANG)
   if pid:data.update(exit_status=status,exit_observed_ms=time.time_ns()/1e6,exit_escape_count=sent);break
   if sent<8 and time.monotonic()>=next_escape:
    term.send('Escape');sent+=1;next_escape=time.monotonic()+.15
   time.sleep(.01)
  else:raise TimeoutError('bounded normal-exit sequence exhausted, no repeated launch')
  assert rawpath.exists()and summary.exists(),'exit-time dump missing'
  data['dump_receipt']=json.load(open(summary));data['exit_time_dump_pass']=data['dump_receipt']['dump_start']['wall_ns']/1e6>=data['measurement_end_ms']
 except BaseException as e:failure=repr(e)
 finally:
  if sampler:sampler.done=True;sampler.join(timeout=2);data['process_samples']=sampler.rows
  if space:space.done=True;space.join(timeout=2);data['space_cpu_load_samples']=space.rows
  if term:
   if 'exit_status'not in data:term.close()
   else:
    term.alive=False
    try:os.close(term.fd)
    except OSError:pass
   term.reader.join(timeout=2)
  data.update(failure=failure,screens=screens);(R/(label+'.json')).write_text(json.dumps(data,indent=2));records.append(dict(label=label,failure=failure));(R/'app-uiops2exit-run-order.json').write_text(json.dumps(records,indent=2))
  if term:
   import shutil
   for p in [perf,perf+'.1']:
    if pathlib.Path(p).exists():shutil.copy2(p,R/('perf-'+label+'.log'+('.1'if p.endswith('.1')else'')))
if any(r['failure']for r in records):raise SystemExit('failure retained; no reruns')
