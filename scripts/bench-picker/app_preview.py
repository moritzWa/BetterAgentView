import pathlib,json,os,time,hashlib
from preview_runtime import Run
from preview_held import configure, prove
from arcpure_gate_observer import Gates
R=pathlib.Path('/home/cua/bench/results')
def navigate(r,position,id,deadline=5):
 end=time.monotonic()+deadline
 while time.monotonic()<end:
  f=r.observe();diff=position-f['selection']
  if not diff:return r.wait(lambda f:f['selected']==id,.5)
  count=min(32,abs(diff));r.term.send(*(['Down']*count if diff>0 else['Up']*count));r.idle(.008)
 raise TimeoutError('bounded canonical final-ID navigation')
def one(binary,label,q,target,identity):
 os.environ['AGENTVIEW_BENCH_LATE_ID']=target['full_id'];gates=Gates(label,identity['mode']=='held');gates.start();preview_gate=configure(label,identity,q);preview_proof=None;r=None;checks=[];loading=[];pin=None;failure=None
 try:
  r=Run(binary,label);r.send(q,q,'paste','fresh-APP-loading',q);preview_proof=prove(r,preview_gate,q,gates,navigate);gates.diagnose(r,q)
  f=r.wait(lambda f:f['filter']==q and f['display_needle']==q and f['top'],15)
  if f['initial_loading']:
   nav=[dict(key='before',frame=f)];old=f['selected']
   try:
    for key in ['Down','Up','Down']:
     stamp=time.time_ns()/1e6;r.term.send(key);f=r.wait(lambda f:f['t_ms']>=stamp and f['selected']!=old,.5);nav.append(dict(key=key,frame=f));old=f['selected']
    pin=dict(id=f['selected'],at_ms=f['t_ms'],candidates=f['candidates'],still_loading=f['initial_loading'],navigation=nav)
   except TimeoutError as e:checks.append(dict(name='preEOF-navigation-observed',pass_=False,reason=str(e),navigation=nav))
  else:checks.append(dict(name='early-loading-pin',pass_=False,reason='current rows afterEOF'))
  end=time.monotonic()+15
  while time.monotonic()<end:
   f=r.observe()
   if f and(not loading or f['t_ms']!=loading[-1]['t_ms']):loading.append(dict(f))
   if f and f['filter']==q and f['complete']:break
   time.sleep(.001)
  else:raise TimeoutError('inventoryEOF+final full answer')
  first_complete=dict(f);after=[f for f in loading if pin and f['t_ms']>pin['at_ms']];drift=[f for f in after if f['selected']!=pin['id']];counts={f['candidates']for f in after}
  checks.append(dict(name='preEOF-ID-stability',pass_=bool(pin and pin['still_loading']and len(counts)>=2 and max(counts)>=pin['candidates']+128 and not drift),pin=pin,later_candidate_counts=sorted(counts),drift=drift))
  r.exported();begin=time.time_ns()/1e6;late=r.command(4)
  if late['position']is not None:
   assert late['id']==target['full_id'];f=navigate(r,late['position'],late['id']);r.command(2);before=r.u64(32);r.term.send('Enter');r.idle(.04);checks.append(dict(name='history-only-target-render-Enter',pass_=r.u64(32)==before+1,rendered=f,target=late,action_counter=before));r.diag.append(dict(kind='postEOF-late-target-navigation-proof',begin_ms=begin,end_ms=time.time_ns()/1e6))
  else:checks.append(dict(name='history-only-target-render-Enter',pass_=False,reason='target absent from final order'))
  for spacing in [.060,.090,.120]:
   r.term.send(*['BSpace']*len(q));r.wait(lambda f:f['filter']==''and f['complete']);state=''
   for char in q:
    state+=char;r.send(char,state,'typing',f'typing-{int(spacing*1000)}ms',q);r.idle(spacing)
   r.complete(r.keys[-1],limit=15);r.exported()
  before=r.u64(32);r.send('BSpace',q[:-1],'backspace','stale-Enter',q);r.send('zzq',q[:-1]+'zzq','paste','stale-Enter',q);r.term.send('Enter');r.idle(.04);checks.append(dict(name='staleEnter-refused',pass_=r.u64(32)==before,action_counter_before=before,action_counter_after=r.u64(32)))
  out=r.finish(dict(identity=identity,query=q,source_target=target,first_complete=first_complete,loading_frames=loading,checks=checks,gate_events=gates.rows,held_FAST_render_proof=gates.proof,held_preview_proof=preview_proof,failure=None,binary_sha256=hashlib.sha256(pathlib.Path(binary).read_bytes()).hexdigest(),scope='native APP full frozen indices; identical fixed shared-memory numeric frames/coarse boundaries; no perframe JSON or primitive probes; proof/map stashes outside query timers; one exit-only BufWriter dump'))
 except BaseException as e:
  failure=repr(e);finish_error=None
  if r:
   try:
    r.shutting_down=True
    r.finish(dict(identity=identity,query=q,source_target=target,checks=checks,loading_frames=loading,gate_events=gates.rows,held_FAST_render_proof=gates.proof,held_preview_proof=preview_proof,failure=failure))
   except BaseException as err:
    finish_error=repr(err)
    try:r.abort()
    except BaseException:pass
  path=R/(label+'.json')
  if not path.exists():
   raw=dict(label=label,identity=identity,query=q,failure=failure,finish_error=finish_error,checks=checks,loading_frames=loading,frames=r.fs if r else[],keys=r.keys if r else[],screens=r.screens if r else[],gate_events=gates.rows,held_FAST_render_proof=gates.proof)
   dump_path=R/(label+'-dump.json')
   if dump_path.exists():
    try:
     dump=json.load(open(dump_path));raw.update(boundaries=dump.get('boundaries',[]),proofs=dump.get('proofs',[]),recovered_failure_dump=True)
    except Exception:pass
   (R/(label+'-failure.json')).write_text(json.dumps(raw,indent=2))
  for prefix in ['perf','stderr']:
   src=pathlib.Path('/home/cua/bench')/(prefix+'-'+label+('.log'if prefix=='perf'else'.txt'))
   if src.exists():
    import shutil;shutil.copy2(src,R/src.name)
 finally:gates.close()
 return dict(label=label,identity=identity,failure=failure,checks_pass=all(c.get('pass_',True)for c in checks))
def main():
 build=json.load(open(R/'app-preview-build.json'));targets=json.load(open(R/'app-native-targets.json'));records=[]
 commits=dict(base='ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7',candidate='9d6d43f312fc00506992f6ed21633c66195ec9a6')
 for mode,order,queries in [('held',['base','candidate'],['lead','archiv lic']),('unheld',['candidate','base'],['archiv lic','lead'])]:
  for arm in order:
   b=build[arm];assert hashlib.sha256(pathlib.Path(b['binary']).read_bytes()).hexdigest()==b['sha256']
   for q in queries:
    label=f'app-preview-{mode}-{arm}-{q.replace(" ","_")}';assert not(R/(label+'.json')).exists();records.append(one(b['binary'],label,q,targets[q],dict(mode=mode,arm=arm,commit=commits[arm],**b)));(R/'app-preview-run-order.json').write_text(json.dumps(records,indent=2))
 if any(r['failure']for r in records):raise SystemExit('APP exception retained; exactly eight cases, no automatic favorable reruns')
if __name__=='__main__':main()
