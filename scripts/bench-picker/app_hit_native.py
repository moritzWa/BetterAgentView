"""Matched APP runner, PREPARED only. Requires exact compiled runtime commits + provenance/export hooks.
No builds or index mutations. One fresh raw PTY per query/arm/repeat; all outcomes retained.
"""
import argparse,os,json,time,pathlib,hashlib,threading
from fix4 import Run
from navigation_next import action_rows
from metadata_observers import SpaceObserver
from hit_gate_observer import HitGates
class MatchedRun(Run):
 def send(self,*args,**kwargs):
  previous=self.keys[-1] if self.keys else None;ended=previous.get("end_ms")if previous else None;result=super().send(*args,**kwargs)
  if previous is not None and ended is not None:previous["end_ms"]=min(ended,previous["end_ms"])
  return result
class ProcessSamples(threading.Thread):
 def __init__(self,pid):super().__init__(daemon=True);self.pid=pid;self.done=False;self.rows=[]
 def run(self):
  while not self.done:
   try:
    rows={l.split(':')[0]:l.split(':',1)[1].strip() for l in pathlib.Path(f'/proc/{self.pid}/status').read_text().splitlines() if ':' in l};self.rows.append(dict(t_ms=time.time_ns()/1e6,VmRSS=rows.get('VmRSS'),VmHWM=rows.get('VmHWM'),runner_status=pathlib.Path('/proc/self/status').read_text()))
   except FileNotFoundError:break
   time.sleep(.02)
def wait(r,predicate,seconds=15):
 end=time.monotonic()+seconds
 while time.monotonic()<end:
  f=r.observe()
  if f and predicate(f):return f.copy()
  time.sleep(.001)
 raise TimeoutError('bounded APP state expectation')
def exported(r,request):
 # Expensive full-map export is explicitly AFTER the query timer. Existing Down wakes one draw.
 begin=time.time_ns()/1e6
 if r.keys:r.keys[-1]["end_ms"]=min(r.keys[-1].get("end_ms",begin),begin)
 out=request.with_suffix('.json');out.unlink(missing_ok=True);request.write_text('export');r.term.send('Down');end=time.monotonic()+5
 result=None
 while time.monotonic()<end:
  try:result=json.loads(out.read_text());break
  except(FileNotFoundError,json.JSONDecodeError):r.idle(.002)
 if result is None:raise TimeoutError('fullmapexportmissing')
 return dict(begin_ms=begin,end_ms=time.time_ns()/1e6,data=result)
def navigate_early(r,key,old):
 stamp=time.time_ns()/1e6;r.term.send(key);return wait(r,lambda f:f['t_ms']>=int(stamp) and f['selected']!=old,.5)
def run_one(binary,label,q,target,identity):
 os.environ['AGENTVIEW_BENCH_LATE_ID']=target['full_id'];request=pathlib.Path('/home/cua/bench/results')/(label+'.map-request');os.environ['AGENTVIEW_BENCH_MAP_REQUEST']=str(request);request.unlink(missing_ok=True)
 gates=HitGates(label,identity['mode']=='held');gates.start();space=SpaceObserver();space.start()
 r=MatchedRun(binary,label);original_observe=r.observe
 def observed():
  f=original_observe();gates.observe(r,f);return f
 r.observe=observed
 sampler=ProcessSamples(r.term.pid);sampler.start();checks=[];exports=[];loading=[];pin=None;failure=None
 try:
  key=r.send(q,q,'paste','fresh-APP-loading',q)
  if gates.held:
   # Query already written immediately. Only diagnostic scripted navigation waits for causal render/deadline.
   until=time.monotonic()+3
   while gates.proof is None and not gates.global_path.with_suffix('.release').exists() and time.monotonic()<until:
    r.observe();time.sleep(.001)
  # Do not wait for generation-current worker readiness. Current-query rows may be labels or history.
  while True:
   f=wait(r,lambda f:f['filter']==q and f.get('display_needle')==q and f.get('top'),15)
   if f['initial_loading']:
    nav=[dict(key='before',frame=f)];old=f['selected']
    try:
     for k in ['Down','Up','Down']:
      f=navigate_early(r,k,old);nav.append(dict(key=k,frame=f));old=f['selected']
    except TimeoutError as e:
     checks.append(dict(name='preEOF-navigation-observed',pass_=False,reason=str(e),navigation=nav));break
    pin=dict(id=f['selected'],at_ms=f['t_ms'],candidates=f['candidates'],still_loading=f['initial_loading'],navigation=nav);break
   checks.append(dict(name='early-loading-pin',pass_=False,reason='first current-query choices already after EOF'));break
  deadline=time.monotonic()+15
  while time.monotonic()<deadline:
   f=r.observe()
   if f and (not loading or f['t_ms']!=loading[-1]['t_ms']):loading.append(f.copy())
   if f and f['filter']==q and f.get('complete'):break
   time.sleep(.001)
  else:raise TimeoutError('inventory EOF + final full answer')
  first_complete=f.copy();after=[x for x in loading if pin and x['t_ms']>pin['at_ms']];drift=[x for x in after if x['selected']!=pin['id']];later_counts={x['candidates'] for x in after};checks.append(dict(name='preEOF-ID-stability',pass_=bool(pin and pin['still_loading'] and len(later_counts)>=2 and max(later_counts)>=pin['candidates']+128 and not drift),pin=pin,later_candidate_counts=sorted(later_counts),drift=drift))
  # Record the actual history-only target timing independently of eventual navigation.
  target_frames=[x for x in r.fs if x.get('filter')==q and x.get('late_history_match') and x.get('late_label_match') is False and x.get('late_position') is not None]
  checks.append(dict(name='history-only-late-target-provenance',pass_=bool(target_frames),source_target=target,first_available=target_frames[0]if target_frames else None))
  exports.append(exported(r,request))
  f=r.observe();position=f.get('late_position')
  if position is not None:
   diff=position-f['selection'];assert abs(diff)<=15000
   # Bounded batches yield UI turns rather than one unbounded key flood.
   nav_deadline=time.monotonic()+5
   while diff:
    if time.monotonic()>nav_deadline:raise TimeoutError("bounded lateID navigation")
    count=min(32,abs(diff));r.term.send(*(['Down']*count if diff>0 else ['Up']*count));r.idle(.008);f=r.observe();diff=position-f['selection']
   f=wait(r,lambda f:f.get('late_on_page') and f['selected']==target['full_id'],2);before=len(action_rows(r.perf));r.term.send('Enter');r.idle(.04);receipts=action_rows(r.perf)[before:];checks.append(dict(name='history-only-target-render-Enter',pass_=len(receipts)==1 and receipts[0]['fenced'] and receipts[0]['target']==target['full_id'],rendered=f,receipts=receipts))
  else:checks.append(dict(name='history-only-target-render-Enter',pass_=False,reason='not in settled choices'))
  for spacing in [.060,.090,.120]:
   r.term.send(*['BSpace']*len(q));wait(r,lambda f:f['filter']=='' and f.get('complete'));state=''
   for char in q:
    state+=char;r.send(char,state,'typing',f'typing-{int(spacing*1000)}ms',q);r.idle(spacing)
   r.complete(r.keys[-1],limit=15);exports.append(exported(r,request))
  before=len(action_rows(r.perf));r.send('BSpace',q[:-1],'backspace','stale-Enter',q);r.send('zzq',q[:-1]+'zzq','paste','stale-Enter',q);r.term.send('Enter');r.idle(.04);receipts=action_rows(r.perf)[before:];checks.append(dict(name='staleEnter-refused',pass_=not receipts,receipts=receipts))
  result=dict(identity=identity,query=q,source_target=target,first_complete=first_complete,loading_frames=loading,checks=checks,exports=exports,process_samples=sampler.rows,space_cpu_load_samples=space.rows,gate_events=gates.rows,held_FAST_render_proof=gates.proof,binary_sha256=hashlib.sha256(pathlib.Path(binary).read_bytes()).hexdigest(),scope='actualAPP; fullfrozenindices; providerCLI stubs; refresh disabled; no migration; freshreader not cachecold')
  r.finish(result)
 except BaseException as e:
  failure=repr(e)
  try:r.finish(dict(identity=identity,query=q,failure=failure,checks=checks,exports=exports,loading_frames=loading,process_samples=sampler.rows,space_cpu_load_samples=space.rows,gate_events=gates.rows,held_FAST_render_proof=gates.proof))
  finally:r.sampler.stop=True;r.term.close()
 finally:sampler.done=True;sampler.join(timeout=2);space.done=True;space.join(timeout=1);gates.close()
 return dict(label=label,failure=failure,checks_pass=all(c.get('pass_',True)for c in checks),query=q,identity=identity)
def main():
 p=argparse.ArgumentParser();p.add_argument('--manifest',required=True);a=p.parse_args();m=json.load(open(a.manifest));arms=m['arms'];assert set(arms)=={'fa8','native35','native0'}
 for name,v in arms.items():
  assert len(v['commit'])==40 and all(c in '0123456789abcdef'for c in v['commit']),('exactcommitrequired',name);assert pathlib.Path(v['binary']).is_file();assert hashlib.sha256(pathlib.Path(v['binary']).read_bytes()).hexdigest()==v['sha256']
 targets=json.load(open(m['targets']));results=[]
 for repeat,order in enumerate([['fa8','native35','native0'],['native0','native35','fa8']]):
  for arm in order:
   for q in (['lead','archiv lic']if repeat==0 else ['archiv lic','lead']):
    label=f'app-native-{arm}-r{repeat}-{q.replace(" ","_")}';results.append(run_one(arms[arm]['binary'],label,q,targets[q],dict(arm=arm,repeat=repeat,**arms[arm])));pathlib.Path('/home/cua/bench/results/app-native-run-order.json').write_text(json.dumps(results,indent=2))
 if any(x['failure']or not x['checks_pass']for x in results):raise SystemExit('APP checks failed; every raw run retained')
if __name__=='__main__':main()
