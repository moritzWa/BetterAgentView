import argparse,os,json,time,hashlib
from fix4 import Run
from navigation_next import action_rows
p=argparse.ArgumentParser();p.add_argument('--binary',required=True);a=p.parse_args();target=json.load(open('/home/cua/bench/results/fa8-late-target.json'))['full_id'];os.environ['AGENTVIEW_BENCH_LATE_ID']=target
r=Run(a.binary,'ui-fa8');checks=[]
try:
 k=r.send('lead','lead','paste','Initial-late-ID','lead');deadline=time.monotonic()+15;first=None;pinned=None;eof=None;late_available=None;late_absent=False;selected_drift=[];frames=[]
 while time.monotonic()<deadline:
  f=r.observe()
  if f:
   if not frames or f['t_ms']!=frames[-1]['t_ms']:frames.append(f.copy())
   if f.get('initial_loading') and not f.get('late_in_inventory'):late_absent=True
   if first is None and f.get('answered')=='lead' and f.get('current') and f['top']:
    first=f.copy();r.term.send('Down');r.idle(.006);r.term.send('Up');r.idle(.006);r.term.send('Down');r.idle(.006);pinned=r.observe()['selected'];f=r.observe()
   if late_available is None and f.get('late_in_inventory') and f.get('late_position') is not None:late_available=f.copy()
   if pinned and f.get('selected')!=pinned:selected_drift.append(f.copy())
   if f.get('candidates',0)>=15000 and not f.get('initial_loading') and f.get('complete') and f.get('answered')=='lead':eof=f.copy();break
  time.sleep(.001)
 if eof is None:raise TimeoutError('fullvisibleinventoryEOF/currentanswer notobserved')
 checks.append(dict(name='pinned-through-inventory-EOF',target=pinned,stable=not selected_drift,drift=selected_drift))
 before=len(action_rows(r.perf));r.term.send('Enter');r.idle(.08);receipts=action_rows(r.perf)[before:];checks.append(dict(name='pinned-Enter-after-EOF',pass_=len(receipts)==1 and receipts[0]['fenced'] and receipts[0]['target']==pinned,receipts=receipts))
 current=r.observe();position=current['late_position'];assert position is not None;diff=position-current['selection'];assert abs(diff)<=64,('lateIDoutsideboundednavigation',position,current['selection']);r.term.send(*(['Down']*diff if diff>=0 else ['Up']*(-diff)));r.idle(.04);late_render=r.observe();screen=r.term.screen()
 before=len(action_rows(r.perf));r.term.send('Enter');r.idle(.06);receipts=action_rows(r.perf)[before:];checks.append(dict(name='late-ID-rendered-and-Enter',target=target,pass_=late_render['late_on_page'] and late_render['selected']==target and len(receipts)==1 and receipts[0]['fenced'] and receipts[0]['target']==target,frame=late_render,screen=screen,receipts=receipts))
 # New-query/stale Enter refusal after the full-load transition.
 before=len(action_rows(r.perf));r.send('BSpace','lea','backspace','stale','lead');r.send('zzq','leazzq','paste','stale','leazzq');r.term.send('Enter');r.idle(.03);stale=action_rows(r.perf)[before:];checks.append(dict(name='stale-Enter-refused',pass_=not stale,receipts=stale))
 out=dict(mode='one-APP-Initial-late-ID-EOF',binary=a.binary,binary_sha256=hashlib.sha256(open(a.binary,'rb').read()).hexdigest(),target=target,first_meaningful_frame=first,late_was_absent_during_load=late_absent,late_first_available_frame=late_available,inventory_EOF_final_frame=eof,loading_frames=frames,checks=checks)
 r.finish(out);assert first is not None and late_absent and late_available is not None;assert not selected_drift;assert all(c.get('pass_',c.get('stable',True)) for c in checks),checks
except BaseException as e:
 try:r.finish(dict(mode='one-APP-Initial-late-ID-EOF',binary=a.binary,target=target,failure=repr(e),checks=checks))
 finally:r.sampler.stop=True;r.term.close()
 raise
