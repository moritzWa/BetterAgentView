import pathlib,time,threading,os
class Gates(threading.Thread):
 def __init__(self,label,held):
  super().__init__(daemon=True);self.held=held;self.done=False;self.rows=[];self.proof=None;self.requested=False;self.global_path=pathlib.Path('/home/cua/bench/results')/(label+'-global.gate');self.fresh_path=pathlib.Path('/home/cua/bench/results')/(label+'-fresh.gate')
  for env,p in [('AGENTVIEW_BENCH_GLOBAL_GATE',self.global_path),('AGENTVIEW_BENCH_FRESH_GATE',self.fresh_path)]:
   for ext in ['.entered','.release']:assert not p.with_suffix(ext).exists(), 'never overwrite earlier gates'
   if held:os.environ[env]=str(p)
   else:os.environ.pop(env,None)
 def release(self,reason):
  p=self.global_path.with_suffix('.release')
  if not p.exists():p.write_text(reason);self.rows.append(dict(event='global_release_written',reason=reason,t_ms=time.time_ns()/1e6))
 def run(self):
  global_end=None;fresh_end=None;deadline=time.monotonic()+120
  while self.held and not self.done and time.monotonic()<deadline:
   now=time.monotonic()
   if global_end is None and self.global_path.with_suffix('.entered').exists():global_end=now+2;self.rows.append(dict(event='global_entry_observed',t_ms=time.time_ns()/1e6))
   if global_end is not None and now>=global_end:self.release('bounded_no_FAST_render_deadline')
   if fresh_end is None and self.fresh_path.with_suffix('.entered').exists():fresh_end=now+.75;self.rows.append(dict(event='fresh_entry_observed',t_ms=time.time_ns()/1e6))
   if fresh_end is not None and now>=fresh_end and not self.fresh_path.with_suffix('.release').exists():self.fresh_path.with_suffix('.release').write_text('fixed750ms');self.rows.append(dict(event='fresh_release_written',t_ms=time.time_ns()/1e6))
   time.sleep(.002)
 def diagnose(self,r,q):
  if not self.held:return
  expected=99 if q=='archiv lic'else 260
  # One canonical scan only after complete known FAST count and priority drain. Never acceptance timing.
  end=time.monotonic()+2
  while time.monotonic()<end and not self.global_path.with_suffix('.release').exists():
   f=r.observe()
   if f and f['filter']==q and f['display_needle']==q and f['current']and f['priority_drained']and f['indexed_count']>=expected and f['initial_loading']and not f['search_complete']:break
   time.sleep(.001)
  else:self.rows.append(dict(event='no_current_drained_FAST_before_deadline'));return
  begin=time.time_ns()/1e6;self.requested=True;target=r.command(1);self.rows.append(dict(event='first_proper_canonical_ordinal',target=target,t_ms=time.time_ns()/1e6))
  if target['position']is None:return
  navigation=[];deadline=time.monotonic()+1.7
  while time.monotonic()<deadline and not self.global_path.with_suffix('.release').exists():
   f=r.observe();diff=target['position']-f['selection']
   if not diff:break
   if diff>=f['page_len']:
    count=min(16,diff//f['page_len']);r.term.send(*['PageDown']*count);navigation.append(dict(key='PageDown',count=count));r.idle(.008)
   else:
    count=min(32,abs(diff));r.term.send(*(['Down']*count if diff>0 else['Up']*count));navigation.append(dict(key='Down'if diff>0 else'Up',count=count));r.idle(.008)
  f=r.observe();held=not self.global_path.with_suffix('.release').exists()
  if not held or f['selected']!=target['id']or not f['current']or f['filter']!=q:
   self.rows.append(dict(event='navigation_not_exact_current_whileheld',target=target,rendered=f));return
  r.command(2);before=r.u64(32);screen=r.term.screen();r.term.send('Enter');r.idle(.025);after=r.u64(32)
  self.proof=dict(target=target,rendered=f,screen_at_render=screen,navigation=navigation,observed_at_ms=time.time_ns()/1e6,action_counter_before=before,action_counter_after=after,global_entered=self.global_path.with_suffix('.entered').exists(),global_release_absent=not self.global_path.with_suffix('.release').exists(),fresh_entered=self.fresh_path.with_suffix('.entered').exists(),fresh_release_absent=not self.fresh_path.with_suffix('.release').exists())
  r.diag.append(dict(kind='held-lower-ranked-FAST-navigation-and-proof',begin_ms=begin,end_ms=time.time_ns()/1e6));self.release('observed_current_FAST_proper_metadata_render_and_Enter')
 def close(self):
  self.done=True;self.join(timeout=2)
  if self.held:self.release('cleanup_after_run');self.fresh_path.with_suffix('.release').write_text('cleanup_after_run')
