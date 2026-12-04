import pathlib,time,threading,os
from navigation_next import action_rows
class HitGates(threading.Thread):
 def __init__(self,label,held):
  super().__init__(daemon=True);self.held=held;self.done=False;self.rows=[];self.proof=None;self.started=False;self.global_path=pathlib.Path('/home/cua/bench/results')/(label+'-global.gate');self.fresh_path=pathlib.Path('/home/cua/bench/results')/(label+'-fresh.gate')
  for name,path in [('AGENTVIEW_BENCH_GLOBAL_GATE',self.global_path),('AGENTVIEW_BENCH_FRESH_GATE',self.fresh_path)]:
   for ext in ['.entered','.release']:path.with_suffix(ext).unlink(missing_ok=True)
   if held:os.environ[name]=str(path)
   else:os.environ.pop(name,None)
 def release(self,reason):
  p=self.global_path.with_suffix('.release')
  if not p.exists():p.write_text(reason);self.rows.append(dict(event='global_release_written',reason=reason,t_ms=time.time_ns()/1e6))
 def run(self):
  global_end=None;fresh_end=None;deadline=time.monotonic()+120
  while self.held and not self.done and time.monotonic()<deadline:
   now=time.monotonic()
   if global_end is None and self.global_path.with_suffix('.entered').exists():
    self.rows.append(dict(event='global_entry_observed',t_ms=time.time_ns()/1e6));global_end=now+2
   if global_end is not None and now>=global_end:self.release('bounded_no_FAST_render_deadline')
   if fresh_end is None and self.fresh_path.with_suffix('.entered').exists():
    self.rows.append(dict(event='fresh_entry_observed',t_ms=time.time_ns()/1e6));fresh_end=now+.75
   if fresh_end is not None and now>=fresh_end and not self.fresh_path.with_suffix('.release').exists():
    self.fresh_path.with_suffix('.release').write_text('fixed750ms');self.rows.append(dict(event='fresh_release_written',t_ms=time.time_ns()/1e6))
   time.sleep(.002)
 def observe(self,r,f):
  if not self.held or self.started or not f:return
  if self.global_path.with_suffix('.release').exists():return
  q=r.keys[0]['query']if r.keys else None
  if not q or f.get('filter')!=q or f.get('display_needle')!=q or not f.get('current')or f.get('search_complete')or not f.get('initial_loading'):return
  if q=='archiv lic' and f.get('indexed_count')!=99:return
  proper=[m for m in f.get('top_metadata',[])if m.get('history_match')and m.get('has_restorable')and m.get('name')and m.get('cwd')and m.get('snippet')]
  selected=next((m for m in proper if m['id']==f.get('selected')),None)
  if not selected:
   if proper:
    pos=next(i for i,m in enumerate(f['top_metadata'])if m['id']==proper[0]['id']);diff=pos-f['selection']
    if abs(diff)<=10 and diff:r.term.send(*(['Down']*diff if diff>0 else ['Up']*(-diff)))
   return
  self.started=True
  before=len(action_rows(r.perf));screen=r.term.screen();self.proof=dict(rendered=dict(f),selected_metadata=selected,proper_top_count=len(proper),screen_at_render=screen,global_entered=self.global_path.with_suffix('.entered').exists(),global_release_absent=True,fresh_entered=self.fresh_path.with_suffix('.entered').exists(),fresh_release_absent=not self.fresh_path.with_suffix('.release').exists(),observed_at_ms=time.time_ns()/1e6)
  r.term.send('Enter');r.idle(.025);receipts=action_rows(r.perf)[before:];self.proof['Enter_receipts']=receipts;self.proof['exact_Enter_pass']=bool(len(receipts)==1 and receipts[0]['fenced']and receipts[0]['target']==selected['id']);self.release('observed_current_FAST_proper_metadata_render')
 def close(self):
  self.done=True;self.join(timeout=1)
  if self.held:
   self.release('cleanup_after_run')
   self.fresh_path.with_suffix('.release').write_text('cleanup_after_run')
