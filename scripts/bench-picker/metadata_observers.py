"""Matched low-overhead observers. No CPU work injection, 250ms read-only sampling."""
import pathlib,threading,time,json
class SpaceObserver(threading.Thread):
 def __init__(self):super().__init__(daemon=True);self.done=False;self.rows=[]
 def run(self):
  while not self.done:
   began=time.monotonic_ns();row=dict(t_ms=time.time_ns()/1e6)
   for name,path in [('cpu','/proc/stat'),('load','/proc/loadavg'),('pressure','/proc/pressure/cpu'),('cgroup','/proc/self/cgroup'),('cpu_stat','/sys/fs/cgroup/cpu.stat'),('cpu_max','/sys/fs/cgroup/cpu.max')]:
    try:row[name]=pathlib.Path(path).read_text()
    except OSError as e:row[name+'_unavailable']=str(e)
   try:
    cg=pathlib.Path('/proc/self/cgroup').read_text().split('0::',1)[1].splitlines()[0];base=pathlib.Path('/sys/fs/cgroup')/cg.lstrip('/')
    for f in ['cpu.stat','cpu.max']:
     try:row['resolved_'+f]=(base/f).read_text()
     except OSError as e:row['resolved_'+f+'_unavailable']=str(e)
   except (IndexError,OSError):pass
   row['observer_read_ns']=time.monotonic_ns()-began;self.rows.append(row);time.sleep(.25)
class FreshGate(threading.Thread):
 def __init__(self,path,seconds=.75):super().__init__(daemon=True);self.path=path;self.seconds=seconds;self.done=False;self.rows=[]
 def run(self):
  deadline=time.monotonic()+120
  while not self.done and time.monotonic()<deadline:
   if self.path.with_suffix('.entered').exists():
    self.rows.append(dict(event='entered_observed',t_ms=time.time_ns()/1e6));until=time.monotonic()+self.seconds
    while not self.done and time.monotonic()<until:time.sleep(.002)
    self.path.with_suffix('.release').write_text('release');self.rows.append(dict(event='release_written',t_ms=time.time_ns()/1e6));return
   time.sleep(.002)
  if self.done:self.path.with_suffix('.release').write_text('cleanup')
